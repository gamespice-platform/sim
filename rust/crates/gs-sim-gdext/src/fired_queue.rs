//! `GSSimFiredQueue`: Fatal Contact's `flush_fired`: the shots a snapshot told of other players' guns, drawn in one
//! call a frame. Each body's muzzle, line and recoil burst are worked out here; a shot reaches the script once, as the
//! gun's own `on_fired_at`. The gun's row is asked of the body when it may have changed, never at every shot.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{BoneAttachment3D, Engine, Node3D, Time};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_weapon::Posture;
use gs_sim_weapon::shot::{Recoil, RecoilState, offset_direction, recoil_rounds};
use std::collections::HashMap;

/// The most rounds one frame may rebuild (a hitch is not a 4000-round burst).
const MAX_SHOTS: i64 = 8;
/// `HELD_SHOT_AIM`: the held gun has `on_fired_at`.
const SHOT_AIM: i64 = 8;
/// Bodies kept before the freed ones are dropped.
const SWEEP_AT: usize = 256;
/// The recoil row's length; the rounds' interval in ticks follows it.
const ROW: usize = 18;

/// Who works a gun's recoil out.
enum Gun {
    /// No recoil pattern: the shot follows the view.
    Off,
    /// A script overrides a hook, or the body's own behaviour does not hold this gun.
    Script,
    Native(Box<Recoil>, i64),
}

/// What a body's row was made from.
#[derive(Clone, PartialEq)]
struct Key {
    gun: StringName,
    rules: i64,
    behaviour: i64,
    rate: i64,
    epoch: u64,
}

struct Burst {
    key: Key,
    gun: Gun,
    state: RecoilState,
    last: i64,
}

/// A body's posture and angles, from its state's columns.
struct Stance {
    position: Vector3,
    yaw: f64,
    pitch: f64,
    speed: f64,
    airborne: bool,
    crouched: bool,
}

impl Stance {
    fn read(state: &Gd<Object>) -> Option<Self> {
        let f: PackedFloat64Array = field(state, &StringName::from("_f"))?;
        let f = f.as_slice();
        if f.len() <= 30 {
            return None;
        }
        Some(Self {
            position: Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32),
            yaw: f[12],
            pitch: field(state, &StringName::from("pitch")).unwrap_or(0.0),
            speed: f64::from(Vector2::new(f[3] as f32, f[5] as f32).length()),
            airborne: f[9] as i64 != 0,
            crouched: f[30] > 0.001,
        })
    }

    fn aim(&self) -> Vector3 {
        let (yaw, pitch) = (self.yaw.to_radians(), self.pitch.to_radians());
        Vector3::new(
            (-yaw.sin() * pitch.cos()) as f32,
            pitch.sin() as f32,
            (-yaw.cos() * pitch.cos()) as f32,
        )
        .normalized_or_zero()
    }
}

fn id_of(object: Option<&Gd<Object>>) -> i64 {
    object.map_or(0, |o| o.instance_id().to_i64())
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFiredQueue {
    kicks: HashMap<i64, Vector2>,
    kick: Vector2,
    eye: f64,
    bursts: HashMap<InstanceId, Burst>,
    epoch: u64,
}

#[godot_api]
impl GSSimFiredQueue {
    #[constant]
    const API: i64 = 1;

    /// The gun's kick by shot kind, `other` for the rest, and the eye's height over the feet.
    #[func]
    fn configure(&mut self, kicks: AnyDictionary, other: Vector2, eye: f64) {
        crate::calls::hit("GSSimFiredQueue.configure");
        // A script constant is an untyped dictionary, which a typed parameter refuses.
        let row = |(k, v): (Variant, Variant)| Some((k.try_to().ok()?, v.try_to().ok()?));
        self.kicks = kicks.iter_shared().filter_map(row).collect();
        self.kick = other;
        self.eye = eye;
    }

    /// Every gun's row is asked again at its next shot (a recoil rule changed).
    #[func]
    fn stale(&mut self) {
        crate::calls::hit("GSSimFiredQueue.stale");
        self.epoch += 1;
    }

    /// Drops one body's burst.
    #[func]
    fn forget(&mut self, body: Gd<Object>) {
        crate::calls::hit("GSSimFiredQueue.forget");
        self.bursts.remove(&body.instance_id());
    }

    /// Draws the queued shots, oldest first, until `budget_usec` is spent (0 = all); a shot held `max_wait` frames is
    /// drawn regardless. Returns how many left the queue.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn flush(
        this: Gd<Self>,
        bodies: AnyArray,
        kinds: PackedInt64Array,
        counts: PackedInt64Array,
        frames: PackedInt64Array,
        frame: i64,
        budget_usec: i64,
        max_wait: i64,
    ) -> i64 {
        crate::calls::hit("GSSimFiredQueue.flush");
        let count = bodies
            .len()
            .min(kinds.len())
            .min(counts.len())
            .min(frames.len());
        let time = Time::singleton();
        let started = time.get_ticks_usec();
        for i in 0..count {
            let spent = (time.get_ticks_usec() - started) as i64;
            let may_wait = max_wait <= 0 || frame - frames[i] < max_wait;
            if budget_usec > 0 && i > 0 && spent >= budget_usec && may_wait {
                return i as i64;
            }
            // A freed body does not convert.
            if let Ok(body) = bodies.at(i).try_to::<Gd<Object>>() {
                Self::draw(&this, body, kinds[i], counts[i]);
            }
        }
        count as i64
    }
}

impl GSSimFiredQueue {
    /// One body's shot. No borrow of the queue is held over a call into script: a gun's hook may fire another.
    fn draw(this: &Gd<Self>, mut body: Gd<Object>, kind: i64, rounds: i64) -> Option<()> {
        let mut held: Gd<Node3D> = field(&body, &StringName::from("held"))?;
        let health: Gd<Object> = field(&body, &StringName::from("health"))?;
        if !field::<bool>(&health, &StringName::from("alive"))? {
            return None;
        }
        // The gun hangs under a bone attachment, which follows the skeleton only at the next skeleton update: brought
        // to this frame's pose first, so the flash and tracer start at the muzzle drawn this frame.
        if let Some(mut bone) = held
            .get_parent()
            .and_then(|mount| mount.get_parent())
            .and_then(|node| node.try_cast::<BoneAttachment3D>().ok())
        {
            bone.on_skeleton_update();
        }
        let (kick, eye) = {
            let queue = this.bind();
            let kick = queue.kicks.get(&kind).copied().unwrap_or(queue.kick);
            (kick, queue.eye)
        };
        let hooks: i64 = field(&body, &StringName::from("_held_hooks")).unwrap_or(0);
        if hooks & SHOT_AIM == 0 {
            held.call("on_fired", &[kick.to_variant(), kind.to_variant()]);
            return Some(());
        }
        let stance = field::<Gd<Object>>(&body, &StringName::from("controller"))
            .and_then(|c| field::<Gd<Object>>(&c, &StringName::from("state")))
            .and_then(|s| Stance::read(&s));
        let view = field::<Gd<Node3D>>(&body, &StringName::from("view"));
        let muzzle = match (view.filter(|v| v.is_inside_tree()), &stance) {
            (Some(view), _) => view.get_global_position(),
            (None, Some(s)) => s.position + Vector3::new(0.0, eye as f32, 0.0),
            (None, None) => return None,
        };
        let aim = match &stance {
            Some(s) => Self::turned(this, &mut body, &held, s, rounds),
            None => Vector3::ZERO,
        };
        held.call(
            "on_fired_at",
            &[
                kick.to_variant(),
                kind.to_variant(),
                muzzle.to_variant(),
                aim.to_variant(),
            ],
        );
        Some(())
    }

    /// The body's view line turned by the bullet offset of the last of `rounds` rounds.
    fn turned(
        this: &Gd<Self>,
        body: &mut Gd<Object>,
        held: &Gd<Node3D>,
        stance: &Stance,
        rounds: i64,
    ) -> Vector3 {
        let aim = stance.aim();
        let arsenal: Option<Gd<Object>> = field(body, &StringName::from("arsenal"));
        let rules: Option<Gd<Object>> = arsenal
            .as_ref()
            .and_then(|a| field(a, &StringName::from("recoil_rules")));
        let on = rules
            .as_ref()
            .and_then(|r| field(r, &StringName::from("enabled")))
            .unwrap_or(false);
        let gun: StringName = held.get("_id").try_to().unwrap_or_default();
        if !on || aim == Vector3::ZERO || gun.is_empty() {
            return aim;
        }
        let behaviour = arsenal.as_ref().and_then(behaviour_of);
        let rate = i64::from(Engine::singleton().get_physics_ticks_per_second()).max(1);
        let tick = Time::singleton().get_ticks_msec() as i64 * rate / 1000;
        let who = body.instance_id();
        let key = Key {
            gun,
            rules: id_of(rules.as_ref()),
            behaviour: id_of(behaviour.as_ref()),
            rate,
            epoch: this.bind().epoch,
        };
        // Asked again with the first shot after a quarter second without one too: a rule may be written without its cvar.
        let known = this
            .bind()
            .bursts
            .get(&who)
            .is_some_and(|b| b.key == key && (tick - b.last) * 4 <= rate);
        if !known {
            let row = body.call("load_shot_row", &[key.gun.to_variant()]);
            this.clone().bind_mut().learn(who, key, &row, tick);
        }
        let mut this_mut = this.clone();
        let mut queue = this_mut.bind_mut();
        let Some(burst) = queue.bursts.get_mut(&who) else {
            return aim;
        };
        burst.last = tick;
        let rounds = rounds.clamp(1, MAX_SHOTS);
        match &burst.gun {
            Gun::Off => aim,
            Gun::Native(gun, interval) => {
                let posture = Posture {
                    speed: stance.speed,
                    airborne: stance.airborne,
                    crouched: stance.crouched,
                    tick,
                    ..Posture::SETTLED
                };
                let (x, y) = recoil_rounds(gun, &posture, rounds, *interval, &mut burst.state);
                let d = offset_direction(Vec3::new(aim.x, aim.y, aim.z), x, y);
                Vector3::new(d.x, d.y, d.z)
            }
            Gun::Script => {
                drop(queue);
                body.call("shot_turned", &[aim.to_variant(), rounds.to_variant()])
                    .try_to()
                    .unwrap_or(aim)
            }
        }
    }

    /// Keeps the row `load_shot_row` answered: empty for no pattern, one number for the script's own, else the recoil
    /// row and the rounds' interval. The burst goes on unless the gun is another one.
    fn learn(&mut self, who: InstanceId, key: Key, row: &Variant, tick: i64) {
        let row: PackedFloat64Array = row.try_to().unwrap_or_default();
        let gun = match row.as_slice() {
            [] => Gun::Off,
            r if r.len() > ROW => Recoil::from_row(&r[..ROW]).map_or(Gun::Script, |gun| {
                Gun::Native(Box::new(gun), (r[ROW] as i64).max(1))
            }),
            _ => Gun::Script,
        };
        if self.bursts.len() >= SWEEP_AT {
            self.bursts
                .retain(|id, _| Gd::<Object>::try_from_instance_id(*id).is_ok());
        }
        let state = self
            .bursts
            .remove(&who)
            .filter(|b| b.key.gun == key.gun && matches!(b.gun, Gun::Native(..)))
            .map(|b| b.state)
            .unwrap_or_default();
        self.bursts.insert(
            who,
            Burst {
                key,
                gun,
                state,
                last: tick,
            },
        );
    }
}

/// `arsenal.current().behaviour`.
fn behaviour_of(arsenal: &Gd<Object>) -> Option<Gd<Object>> {
    let current: i64 = field(arsenal, &StringName::from("_current"))?;
    let slots: AnyDictionary = field(arsenal, &StringName::from("_slots"))?;
    let slot: Gd<Object> = slots.get(current)?.try_to().ok()?;
    field(&slot, &StringName::from("behaviour"))
}
