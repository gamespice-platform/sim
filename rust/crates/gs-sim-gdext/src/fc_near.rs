//! Fatal Contact's two walks over the players that need the world or their nodes: whose motor may ask the map's collision
//! mirror this tick, and who can pick up a drop.

use godot::builtin::AnyDictionary;
use godot::classes::{
    AnimatableBody3D, Node, Node3D, PhysicsDirectSpaceState3D, PhysicsShapeQueryParameters3D,
    RigidBody3D, SphereShape3D, StaticBody3D,
};
use godot::prelude::*;

use crate::names::{alive, held, names, read};
use crate::stock::Stock;

/// A crowded sphere is not sorted through: this many answers or more counts as something unmirrored near.
const NEAR_MAX: i32 = 32;

static WORLD: Stock = Stock::new("gs_fps_physics_body.gd", &["set_trace_world"]);
static HULL: Stock = Stock::new("gs_fps_hull_body.gd", &[]);
static PLAYER: Stock = Stock::new("fc_player.gd", &["is_alive"]);

names!(Keys {
    controller, body, inner, state, _f, tunables, stand_height, collision_mask, pass_out_mask, exclude,
    _trace_world, set_trace_world, health, trace_dynamic, is_alive, alive_flag = "alive",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Sends each player's native motor to the map's mirror, or back to the space beside anything the mirror does not hold.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTraceNear {
    /// Metres around a player's middle, plus this tick's travel, that must hold only the mirror's static brushes.
    #[var]
    #[init(val = 2.5)]
    radius: f64,
    /// The mirror holds the map's physics props (bodies with the `phys_prop` meta) as movers, so one near is no
    /// reason to ask the space.
    #[var]
    props_held: bool,
    ball: Option<Gd<SphereShape3D>>,
    ask: Option<Gd<PhysicsShapeQueryParameters3D>>,
}

#[godot_api]
impl GSSimTraceNear {
    /// Points the native motor of each of [param players] (nodes with a `controller`) at [param mirror], or at the
    /// physics space when [method clear] says no, or for all with no mirror. [param delta] is a tick in seconds.
    /// Returns how many ask the mirror and how many were sent back for something near.
    #[func]
    fn bind_all(
        &mut self,
        players: AnyArray,
        mirror: Option<Gd<Object>>,
        root: Option<Gd<Node3D>>,
        delta: f64,
    ) -> Vector2i {
        crate::calls::hit("GSSimTraceNear.bind_all");
        let mut space = root.as_ref().and_then(space_of);
        let mut told = Vector2i::ZERO;
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            let found = KEYS.with(|k| {
                let controller = alive::<Object>(&player, &k.controller)?;
                let world = world_of(held(&controller, &k.body)?)?;
                Some((controller, world))
            });
            let Some((controller, mut world)) = found else {
                continue;
            };
            let near = mirror.is_some()
                && !self.open(&controller, &world, space.as_mut(), root.as_ref(), delta);
            told.y += i32::from(near);
            let to = if near { None } else { mirror.clone() };
            told.x += i32::from(send(&mut world, to));
        }
        told
    }

    /// Whether everything [param world] (a `GSFpsPhysicsBody`) could touch this tick is in the motor's mirror: within
    /// [member radius] plus [param travel] of the middle of a player [param height] tall at [param feet] there is only
    /// static brush under [param root] that it does not exclude.
    #[func]
    fn clear(
        &mut self,
        world: Gd<Object>,
        feet: Vector3,
        height: f64,
        travel: f64,
        root: Gd<Node3D>,
    ) -> bool {
        crate::calls::hit("GSSimTraceNear.clear");
        space_of(&root)
            .is_some_and(|mut space| self.is_clear(&world, feet, height, travel, &mut space, &root))
    }
}

impl GSSimTraceNear {
    fn open(
        &mut self,
        controller: &Gd<Object>,
        world: &Gd<Object>,
        space: Option<&mut Gd<PhysicsDirectSpaceState3D>>,
        root: Option<&Gd<Node3D>>,
        delta: f64,
    ) -> bool {
        let (Some(space), Some(root)) = (space, root) else {
            return false;
        };
        let read = KEYS.with(|k| {
            let state = held::<Object>(controller, &k.state)?;
            let tunables = held::<Object>(controller, &k.tunables)?;
            let f: PackedFloat64Array = read(&state, &k._f);
            let [x, y, z, vx, vy, vz, ..] = *f.as_slice() else {
                return None;
            };
            let feet = Vector3::new(x as f32, y as f32, z as f32);
            let speed = Vector3::new(vx as f32, vy as f32, vz as f32).length();
            Some((
                feet,
                f64::from(speed),
                read::<f64>(&tunables, &k.stand_height),
            ))
        });
        read.is_some_and(|(feet, speed, height)| {
            self.is_clear(world, feet, height, speed * delta, space, root)
        })
    }

    fn is_clear(
        &mut self,
        world: &Gd<Object>,
        feet: Vector3,
        height: f64,
        travel: f64,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        root: &Gd<Node3D>,
    ) -> bool {
        let ball = self.ball.get_or_insert_with(SphereShape3D::new_gd);
        let ask = self.ask.get_or_insert_with(|| {
            let mut ask = PhysicsShapeQueryParameters3D::new_gd();
            ask.set_shape(&*ball);
            ask.set_collide_with_areas(false);
            ask
        });
        ball.set_radius((self.radius + travel) as f32);
        let middle = feet + Vector3::new(0.0, (height * 0.5) as f32, 0.0);
        ask.set_transform(Transform3D::new(Basis::IDENTITY, middle));
        KEYS.with(|k| {
            let mask = read::<i64>(world, &k.collision_mask) | read::<i64>(world, &k.pass_out_mask);
            ask.set_collision_mask(mask as u32);
            let hits = space.intersect_shape_ex(&*ask).max_results(NEAR_MAX).done();
            if hits.len() >= NEAR_MAX as usize {
                return false;
            }
            if hits.is_empty() {
                return true;
            }
            let exclude: Array<Rid> = read(world, &k.exclude);
            let props_held = self.props_held;
            hits.iter_shared().all(|hit| {
                let collider = hit.get("collider");
                if props_held
                    && collider
                        .as_ref()
                        .and_then(|c| c.try_to::<Gd<RigidBody3D>>().ok())
                        .is_some_and(|b| b.has_meta("phys_prop"))
                {
                    return true;
                }
                let Some(body) = collider.and_then(|c| c.try_to::<Gd<StaticBody3D>>().ok()) else {
                    return false;
                };
                let rid = hit
                    .get("rid")
                    .and_then(|r| r.try_to::<Rid>().ok())
                    .unwrap_or(Rid::Invalid);
                let node = body.clone().upcast::<Node>();
                body.try_cast::<AnimatableBody3D>().is_err()
                    && !node.is_in_group(&k.trace_dynamic)
                    && root.is_ancestor_of(&node)
                    && !exclude.contains(rid)
            })
        })
    }
}

fn space_of(root: &Gd<Node3D>) -> Option<Gd<PhysicsDirectSpaceState3D>> {
    if !root.is_inside_tree() {
        return None;
    }
    root.get_world_3d()?.get_direct_space_state()
}

/// The map body whose native motor takes a trace world, unwrapped from a hull body; none for a built-in map's flat one.
fn world_of(body: Gd<Object>) -> Option<Gd<Object>> {
    let body = if HULL.extends(&body) {
        KEYS.with(|k| held::<Object>(&body, &k.inner))?
    } else {
        body
    };
    WORLD.extends(&body).then_some(body)
}

/// Tells `world` its mirror when that changes; a class with a `set_trace_world` of its own is told every tick. Whether it asks a mirror.
fn send(world: &mut Gd<Object>, mirror: Option<Gd<Object>>) -> bool {
    KEYS.with(|k| {
        if WORLD.own(world) == 0 {
            let had = alive::<Object>(world, &k._trace_world).map(|m| m.instance_id());
            if had == mirror.as_ref().map(|m| m.instance_id()) {
                return mirror.is_some();
            }
        }
        world
            .call(&k.set_trace_world, &[mirror.to_variant()])
            .booleanize()
    })
}

/// Who can pick up a drop this tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSweepers {}

#[godot_api]
impl GSSimFcSweepers {
    /// Fills [param into] with the living of [param players] (player by id) in the order of [param ids].
    #[func]
    fn fill(&self, into: AnyDictionary, players: AnyDictionary, ids: PackedInt64Array) {
        crate::calls::hit("GSSimFcSweepers.fill");
        let target = into.to_variant();
        for &id in ids.as_slice() {
            let Some(held_player) = players.get(&id.to_variant()) else {
                continue;
            };
            let Ok(mut player) = held_player.try_to::<Gd<Object>>() else {
                continue;
            };
            let living = KEYS.with(|k| {
                if PLAYER.own(&player) != 0 {
                    return player.call(&k.is_alive, &[]).booleanize();
                }
                held::<Object>(&player, &k.health).is_some_and(|h| read(&h, &k.alive_flag))
            });
            if living {
                target.call("set", &[id.to_variant(), held_player]);
            }
        }
    }
}

/// `rows` with only the players whose turn of `stride` ticks `tick` is; the rest are -1.
pub(crate) fn on_stride(
    ids: &[i64],
    mut rows: PackedInt32Array,
    tick: i64,
    stride: i64,
) -> PackedInt32Array {
    for (row, id) in rows.as_mut_slice().iter_mut().zip(ids) {
        if (tick + id).rem_euclid(stride.max(1)) != 0 {
            *row = -1;
        }
    }
    rows
}

/// The players' loop's small walks over a tick's rows, and where the people talking stand.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRows {
    kept: Vec<i32>,
}

#[godot_api]
impl GSSimFcRows {
    /// [param rows] with the first [param done] left out (-1); [method show] puts them back.
    #[func]
    fn hide(&mut self, mut rows: PackedInt32Array, done: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimFcRows.hide");
        let n = (done.max(0) as usize).min(rows.len());
        let held = &mut rows.as_mut_slice()[..n];
        self.kept.clear();
        self.kept.extend_from_slice(held);
        held.fill(-1);
        rows
    }

    /// [param rows] with what the last [method hide] left out in place again.
    #[func]
    fn show(&self, mut rows: PackedInt32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimFcRows.show");
        for (row, &kept) in rows.as_mut_slice().iter_mut().zip(&self.kept) {
            *row = kept;
        }
        rows
    }

    /// The first of [param rows] past place [param after] that is zero or more, or -1.
    #[func]
    fn next(&self, rows: PackedInt32Array, after: i64) -> i32 {
        crate::calls::hit("GSSimFcRows.next");
        let from = (after + 1).max(0) as usize;
        let found = rows.as_slice().iter().skip(from).find(|&&row| row >= 0);
        found.copied().unwrap_or(-1)
    }

    /// The first place in [param rows] that is not -1; their count when there is none.
    #[func]
    fn first(&self, rows: PackedInt32Array) -> i64 {
        crate::calls::hit("GSSimFcRows.first");
        let rows = rows.as_slice();
        rows.iter().position(|&row| row != -1).unwrap_or(rows.len()) as i64
    }

    /// [param rows] with only the players whose turn of [param stride] ticks [param tick] is; the rest are -1.
    #[func]
    fn every(
        &self,
        ids: PackedInt64Array,
        rows: PackedInt32Array,
        tick: i64,
        stride: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFcRows.every");
        on_stride(ids.as_slice(), rows, tick, stride)
    }

    /// Tells [param voice] (gs-voice's manager) where each of its active speakers stands, from [param players] by id.
    #[func]
    fn place_speakers(&self, mut voice: Gd<Object>, players: AnyDictionary) {
        crate::calls::hit("GSSimFcRows.place_speakers");
        let speaking = voice.call("active_speakers", &[]);
        let Ok(speaking) = speaking.try_to::<PackedInt64Array>() else {
            return;
        };
        for &id in speaking.as_slice() {
            let player = players
                .get(&id.to_variant())
                .and_then(|p| p.try_to::<Gd<Object>>().ok());
            let at = player.and_then(|p| {
                KEYS.with(|k| {
                    let state = held::<Object>(&held::<Object>(&p, &k.controller)?, &k.state)?;
                    let f: PackedFloat64Array = read(&state, &k._f);
                    let [x, y, z, ..] = *f.as_slice() else {
                        return None;
                    };
                    Some(Vector3::new(x as f32, y as f32, z as f32))
                })
            });
            if let Some(at) = at {
                voice.call("set_speaker_position", &[id.to_variant(), at.to_variant()]);
            }
        }
    }
}
