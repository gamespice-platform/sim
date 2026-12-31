//! `GSSimFigureMind`: what one figure decides each step before it is posed: its movement state,
//! stance and hold blends, clip and rate, and where its legs point.
//!
//! The twin of gs-player-char's `GSHumanoidFigure._step_state`, `_clip_for` and
//! `GSHumanoidLegs.update`; the kernel is `gs_sim_figure::mind`. This side owns the state from step
//! to step, reads the motion dictionary and casts the wall rays; the script pushes the figure's
//! settings when one changes. `GSSimFigureBatch.mind` steps every figure of a frame in one call.
//! Drawing only.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_figure::mind::{Flags, Gait, Hold, Mind, Motion, Now, Out, Tune};
use gs_sim_math::Vec3;

use crate::figure::xf;

/// Values a step returns for each figure: see [method GSSimFigureMind.step].
pub(crate) const OUT_STRIDE: usize = 11;

/// The motion dictionary's keys, made once: a script's `String` and `StringName` keys both match.
pub(crate) struct Keys {
    alive: Variant,
    on_floor: Variant,
    speed: Variant,
    vertical: Variant,
    crouched: Variant,
    swimming: Variant,
    climbing: Variant,
    sliding: Variant,
    crouch: Variant,
    wall_running: Variant,
    wall: Variant,
    sprinting: Variant,
    velocity: Variant,
}

impl Default for Keys {
    fn default() -> Self {
        let key = |name: &str| StringName::from(name).to_variant();
        Self {
            alive: key("alive"),
            on_floor: key("on_floor"),
            speed: key("speed"),
            vertical: key("vertical"),
            crouched: key("crouched"),
            swimming: key("swimming"),
            climbing: key("climbing"),
            sliding: key("sliding"),
            crouch: key("crouch"),
            wall_running: key("wall_running"),
            wall: key("wall"),
            sprinting: key("sprinting"),
            velocity: key("velocity"),
        }
    }
}

impl Keys {
    pub(crate) fn read(&self, d: &AnyDictionary) -> Motion {
        let num = |key: &Variant| d.get(key).and_then(|v| v.try_to_relaxed::<f64>().ok());
        let on = |key: &Variant, or: bool| d.get(key).map_or(or, |v| v.booleanize());
        let velocity = d
            .get(&self.velocity)
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or_default();
        Motion {
            alive: on(&self.alive, true),
            on_floor: on(&self.on_floor, true),
            speed: num(&self.speed).unwrap_or(0.0),
            vertical: num(&self.vertical).unwrap_or(0.0),
            crouched: on(&self.crouched, false),
            swimming: on(&self.swimming, false),
            climbing: on(&self.climbing, false),
            sliding: on(&self.sliding, false),
            crouch: num(&self.crouch),
            wall_running: on(&self.wall_running, false),
            no_wall: d
                .get(&self.wall)
                .and_then(|v| v.try_to::<Plane>().ok())
                .is_some_and(|p| p.normal == Vector3::ZERO),
            has_sprinting: d.contains_key(&self.sprinting),
            velocity: Vec3::new(velocity.x, velocity.y, velocity.z),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimFigureMind {
    mind: Mind,
    keys: Keys,
    /// The rig's own clips for a downed body, shared with the script.
    downed_clips: AnyDictionary,
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
}

#[godot_api]
impl IRefCounted for GSSimFigureMind {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            mind: Mind::new(),
            keys: Keys::default(),
            downed_clips: VarDictionary::new().upcast_any_dictionary(),
            space: None,
            query: PhysicsRayQueryParameters3D::new_gd(),
        }
    }
}

#[godot_api]
impl GSSimFigureMind {
    /// 2: [method flags]' bits 17 and 18, the clips of a body off the floor chosen here, and clip 21 (the air tuck).
    /// 3: the air state is held over the touch between two hops. Callers require it, so an older library leaves the figure to
    /// the script.
    #[constant]
    const API: i64 = 3;

    /// The figure's numbers, in order: height, sprint speed, run clip's top speed, wall reach, floor
    /// mask, then `GSAnimationLocomotion`'s run, run exit, move and move exit speeds, air grace, jump
    /// speed, land time, land threshold and land stride speed. A shorter list changes nothing.
    #[func]
    pub(crate) fn tune(&mut self, values: PackedFloat64Array) {
        crate::calls::hit("GSSimFigureMind.tune");
        let &[
            height,
            sprint_speed,
            run_clip_max_speed,
            wall_reach,
            floor_mask,
            run_speed,
            run_exit_speed,
            move_speed,
            move_exit_speed,
            air_grace,
            jump_speed,
            land_time,
            land_threshold,
            land_stride_speed,
        ] = values.as_slice()
        else {
            return;
        };
        self.mind.tune = Tune {
            height,
            sprint_speed,
            run_clip_max_speed,
            wall_reach,
            floor_mask: floor_mask as i64,
            run_speed,
            run_exit_speed,
            move_speed,
            move_exit_speed,
            air_grace,
            jump_speed,
            land_time,
            land_threshold,
            land_stride_speed,
        };
        self.query
            .set_collision_mask(self.mind.tune.floor_mask as u32);
    }

    /// How fast the standing and crouched idle clips play; 0 (the start) is the authored once a second.
    #[func]
    pub(crate) fn idle_rate(&mut self, rate: f64) {
        crate::calls::hit("GSSimFigureMind.idle_rate");
        if rate.is_finite() {
            self.mind.idle_rate = rate.clamp(0.0, 4.0);
        }
    }

    /// How the figure starts, stops and changes gait, each 0 for off. Leaving a stand with at least [param start_accel]
    /// (m/s2) goes straight into the run or the sprint; slowing by more than [param brake] (m/s2) keeps a sprint
    /// until the run's exit speed, not flashing the run; below [param sprint_min] (m/s) the game's `sprinting` alone is not drawn as a sprint.
    #[func]
    pub(crate) fn gait(&mut self, start_accel: f64, brake: f64, sprint_min: f64) {
        crate::calls::hit("GSSimFigureMind.gait");
        self.mind.gait = Gait {
            start_accel,
            brake,
            sprint_min,
        };
    }

    /// The figure's switches: [param hold] as `GSHumanoidFigure.Hold`, [param bits] as
    /// `GSHumanoidNativeMind`'s flag constants, and [param downed_clips] read when it is downed.
    #[func]
    pub(crate) fn flags(&mut self, hold: i64, bits: i64, downed_clips: AnyDictionary) {
        crate::calls::hit("GSSimFigureMind.flags");
        let on = |bit: u32| bits & (1 << bit) != 0;
        self.mind.flags = Flags {
            hold: match hold {
                1 => Hold::Gun,
                2 => Hold::Melee,
                _ => Hold::None,
            },
            downed: on(0),
            propped: on(1),
            seated: on(2),
            driving: on(3),
            sprinting: on(4),
            zombie_gait: on(5),
            overlay: on(6),
            overlay_loop: on(7),
            action: on(8),
            action_full: on(9),
            on_sprint: on(10),
            anim: on(11),
            has_drive: on(12),
            has_slide: on(13),
            has_zombie_idle: on(14),
            has_zombie_walk: on(15),
            has_sprint: on(16),
            air: on(17),
            has_air_tuck: on(18),
            slung: on(19),
            own_propped: false,
            own_crawl: false,
        };
        self.downed_clips = downed_clips;
    }

    /// The physics space the wall rays are cast in, or null outside the tree.
    #[func]
    fn set_space(&mut self, space: Option<Gd<PhysicsDirectSpaceState3D>>) {
        crate::calls::hit("GSSimFigureMind.set_space");
        self.space = space;
    }

    /// The next step takes its blends as they are instead of easing to them.
    #[func]
    fn resume(&mut self) {
        crate::calls::hit("GSSimFigureMind.resume");
        self.mind.resume();
    }

    /// Forgets the movement state, as `GSAnimationLocomotion.forget_state`.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimFigureMind.forget");
        self.mind.forget();
    }

    /// One step of [param delta] seconds at [param speed], standing at [param at]. [param bits]: 1 in
    /// the tree, 2 the support hand has a grip, 4 the game's carry style takes two hands, 8 the wall
    /// run is eased in. Returns eleven values: the state's index, bits (1 stop the action, 2 carrying,
    /// 4 pumping, 8 standing, 16 legs backward, 32 the run is drawn as a sprint), the crouch, fold,
    /// sprint, climb and support blends, the legs' twist and speed along it, and the clip's index and
    /// rate. [param motion] may be a typed Dictionary: a game's `Dictionary[String, Variant]` is one, and
    /// a `VarDictionary` parameter refuses it by aborting the process.
    #[func]
    fn step(
        &mut self,
        motion: AnyDictionary,
        at: Transform3D,
        delta: f64,
        speed: f64,
        bits: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureMind.step");
        PackedFloat64Array::from(self.run(&motion, &at, delta, speed, bits))
    }
}

impl GSSimFigureMind {
    /// [method step] for a caller with a list of its own.
    pub(crate) fn run(
        &mut self,
        motion: &AnyDictionary,
        at: &Transform3D,
        delta: f64,
        speed: f64,
        bits: i64,
    ) -> [f64; OUT_STRIDE] {
        if self.mind.flags.downed {
            let own = &self.downed_clips;
            self.mind.flags.own_propped = own
                .get("propped")
                .is_some_and(|v| !v.stringify().is_empty());
            self.mind.flags.own_crawl = own.contains_key("crawl");
        }
        let now = Now {
            at: xf(at),
            in_tree: bits & 1 != 0,
            delta,
            speed,
            grip: bits & 2 != 0,
            two_handed: bits & 4 != 0,
            on_wall: bits & 8 != 0,
        };
        let motion = self.keys.read(motion);
        let (space, query) = (&mut self.space, &mut self.query);
        let out = self.mind.step(&motion, &now, |from, to| {
            let space = space.as_mut()?;
            query.set_from(Vector3::new(from.x, from.y, from.z));
            query.set_to(Vector3::new(to.x, to.y, to.z));
            Some(!space.intersect_ray(&*query).is_empty())
        });
        self.told(&out)
    }

    fn told(&self, out: &Out) -> [f64; OUT_STRIDE] {
        let m = &self.mind;
        let bits = i32::from(out.stop)
            | i32::from(out.carrying) << 1
            | i32::from(out.pumping) << 2
            | i32::from(out.standing) << 3
            | i32::from(m.backward) << 4
            | i32::from(m.sprint_clip) << 5;
        [
            f64::from(m.state as u8),
            f64::from(bits),
            m.crouch_amount,
            m.fold,
            m.sprint,
            m.climb,
            m.support_weight,
            m.twist,
            m.along_speed,
            f64::from(out.clip as i8),
            out.rate,
        ]
    }
}
