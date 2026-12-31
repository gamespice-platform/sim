//! `GSSimCameraProbe`: GameSpice Core's `GSCameraProbe`, whole: a sphere swept from a pivot to where the camera wants to
//! be, the look-ahead sweeps and the ease (`gs_sim_present::camera_arm`), and a `GSCameraBoom`'s frame in the same call.

use godot::classes::{PhysicsDirectSpaceState3D, World3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::camera_arm::{Arm, Tuning};

use crate::camera_sweep::Sweep;
use crate::game_frame::float;
use crate::names::{held, names, read};
use crate::stock::Stock;

/// What a game's own boom may change of a frame.
static BOOM: Stock = Stock::new(
    "gs_camera_boom.gd",
    &["wanted_local", "wanted_global", "place"],
);
const WANTED: u32 = 3;
const PLACE: u32 = 4;

names!(Keys {
    world,
    collision_mask,
    radius,
    skin,
    look_ahead,
    pull_in_time,
    ease_out_time,
    cut_distance,
    still_recheck,
    excluded = "_excluded",
    resolve,
});

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCameraProbe {
    keys: Keys,
    arm: Arm,
    sweep: Option<Sweep>,
}

#[godot_api]
impl GSSimCameraProbe {
    /// Where the camera of [param probe] (a `GSCameraProbe`: its world, sizes, times and exclusions) may be this frame.
    #[func]
    pub(crate) fn resolve(
        &mut self,
        probe: Gd<RefCounted>,
        pivot: Vector3,
        wanted: Vector3,
        delta: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimCameraProbe.resolve");
        self.step(&probe, pivot, wanted, delta)
    }

    /// [method resolve] for [param boom], its children put at the answer. The boom's length. [param hooked]: a game's
    /// probe has its own `resolve`, which is asked instead.
    #[func(gd_self)]
    fn place(
        mut this: Gd<Self>,
        mut probe: Gd<RefCounted>,
        boom: Gd<Node3D>,
        wanted: Vector3,
        delta: f64,
        hooked: bool,
    ) -> f64 {
        crate::calls::hit("GSSimCameraProbe.place");
        let frame = boom.get_global_transform();
        let pivot = frame.origin;
        let (mut at, mut length) = (Vector3::ZERO, 0.0);
        if f64::from(pivot.distance_to(wanted)) >= 0.0001 {
            let got = if hooked {
                // Nothing here is borrowed: the game's resolve may call the stock one.
                let name = this.bind().keys.resolve.clone();
                let args = [pivot.to_variant(), wanted.to_variant(), delta.to_variant()];
                probe.call(&name, &args).try_to().unwrap_or(wanted)
            } else {
                this.bind_mut().step(&probe, pivot, wanted, delta)
            };
            length = f64::from(pivot.distance_to(got));
            // A boom scaled to nothing has no inside to place a camera in.
            if frame.basis.determinant() != 0.0 {
                at = frame.affine_inverse() * got;
            }
        }
        for child in boom.get_children().iter_shared() {
            if let Ok(mut child) = child.try_cast::<Node3D>() {
                child.set_position(at);
            }
        }
        length
    }

    /// A frame of [param boom], a `GSCameraBoom`: where it wants its camera, and [method place] with its [param probe].
    /// With [param own_frame] it is the node's own frame, which does nothing with `auto_place` off.
    #[func(gd_self)]
    pub(crate) fn boom(
        this: Gd<Self>,
        mut boom: Gd<Node3D>,
        mut probe: Gd<RefCounted>,
        delta: f64,
        own_frame: bool,
    ) {
        crate::calls::hit("GSSimCameraProbe.boom");
        if own_frame && !boom.get("auto_place").booleanize() {
            return;
        }
        let own = BOOM.own(&boom);
        if own_frame && own & PLACE != 0 {
            boom.call("place", &[delta.to_variant()]);
            return;
        }
        if !boom.is_inside_tree() {
            return;
        }
        if probe.get("world").is_nil() {
            probe.set("world", &boom.get_world_3d().to_variant());
        }
        let wanted = if own & WANTED != 0 {
            let wanted = boom.call("wanted_global", &[]);
            wanted.try_to::<Vector3>().unwrap_or_default()
        } else {
            let part = |name: &str| float(&boom.get(name)) as f32;
            let local = Vector3::new(part("side_offset"), 0.0, part("spring_length"));
            boom.get_global_transform() * local + Vector3::UP * part("lift")
        };
        let hooked = probe.get("_hooked").booleanize();
        let length = Self::place(this, probe, boom.clone(), wanted, delta, hooked);
        boom.set("_length", &length.to_variant());
    }

    /// Forgets the eased distance.
    #[func]
    pub(crate) fn reset(&mut self) {
        crate::calls::hit("GSSimCameraProbe.reset");
        self.arm.reset();
    }

    /// The distance now, the hard limit, how far it cut the eased answer short, and the length asked for.
    #[func]
    fn state(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimCameraProbe.state");
        let a = &self.arm;
        PackedFloat64Array::from([a.distance, a.hard, a.snapped, a.length])
    }

    /// `GSCameraProbe.clear_length`. [param exclude] is an `Array[RID]`.
    #[func]
    fn clear_length(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        from: Vector3,
        to: Vector3,
        radius: f64,
        mask: i64,
        exclude: Variant,
    ) -> f64 {
        crate::calls::hit("GSSimCameraProbe.clear_length");
        let Some(mut space) = space else {
            return f64::from(from.distance_to(to));
        };
        self.swept(radius, mask, &exclude)
            .clear_length(&mut space, from, to)
    }

    /// `GSCameraProbe.is_inside`. [param exclude] is an `Array[RID]`.
    #[func]
    fn is_inside(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        point: Vector3,
        radius: f64,
        mask: i64,
        exclude: Variant,
    ) -> bool {
        crate::calls::hit("GSSimCameraProbe.is_inside");
        let Some(mut space) = space else {
            return false;
        };
        self.swept(radius, mask, &exclude).inside(&mut space, point)
    }
}

impl GSSimCameraProbe {
    fn swept(&mut self, radius: f64, mask: i64, exclude: &Variant) -> &mut Sweep {
        let sweep = self.sweep.get_or_insert_with(Sweep::new);
        sweep.aim(radius, mask as u32);
        sweep.exclude(&exclude.try_to::<Array<Rid>>().unwrap_or_default());
        sweep
    }

    fn step(
        &mut self,
        probe: &Gd<RefCounted>,
        pivot: Vector3,
        wanted: Vector3,
        delta: f64,
    ) -> Vector3 {
        let space = held::<World3D>(probe, &self.keys.world)
            .and_then(|world| world.get_direct_space_state());
        let Some(mut space) = space else {
            self.arm.moved(v(pivot), v(wanted));
            return wanted;
        };
        let k = &self.keys;
        let radius = read::<f64>(probe, &k.radius) + read::<f64>(probe, &k.skin);
        let mask = read::<i64>(probe, &k.collision_mask);
        let tuning = Tuning {
            look_ahead: read(probe, &k.look_ahead),
            pull_in: read(probe, &k.pull_in_time),
            ease_out: read(probe, &k.ease_out_time),
            cut_distance: read(probe, &k.cut_distance),
            still_recheck: read(probe, &k.still_recheck),
        };
        let exclude = read::<Array<Rid>>(probe, &k.excluded);
        let sweep = self.sweep.get_or_insert_with(Sweep::new);
        sweep.aim(radius, mask as u32);
        sweep.exclude(&exclude);
        g(self
            .arm
            .resolve(v(pivot), v(wanted), delta, &tuning, &mut |a, b| {
                sweep.clear_length(&mut space, g(a), g(b))
            }))
    }
}
