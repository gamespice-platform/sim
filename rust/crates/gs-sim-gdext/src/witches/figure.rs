//! `GSSimWitchFigure`: one drawn frame of mg-look-at-me's witch (`LmWitch`) and clown (`LmClown`).
//!
//! The script nodes build themselves and keep the state; the numbers and the writes to the node,
//! its clip, its bones and its lights are made here. The draw loop and the scare view call the
//! functions below directly; the methods are for a tool that poses one by hand.

use godot::classes::light_3d::Param;
use godot::classes::{
    AnimationPlayer, MeshInstance3D, OmniLight3D, RandomNumberGenerator, Skeleton3D,
    StandardMaterial3D,
};
use godot::prelude::*;

use super::scares::{lerp, move_toward};
use crate::names::{held, names, read, write};

names!(Keys {
    last_at = "_last_at", stride, seeing, listening, fan, skeleton = "_skeleton", head_bone = "_head_bone",
    anim = "_anim", clip = "_clip", lunge_left = "_lunge_left", fan_material = "_fan_material",
    eyes_material = "_eyes_material", glow = "_glow",
    attack, idle, attack_idle, walk,
    t = "_t", jitter = "_jitter", jitter_left = "_jitter_left", rng = "_rng", eyes = "_eyes", eye_rest = "_eye_rest",
    mouth, mouth_now = "_mouth_now", jaw = "_jaw",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How far the head is cocked when she listens, in radians.
const LISTEN_TILT: f64 = 0.45;
/// The fan's alpha, the eyes' emission and the glow's energy: calm, and seeing you.
const FAN: (f64, f64) = (0.07, 0.26);
const EYES: (f64, f64) = (1.6, 2.2);
const GLOW: (f64, f64) = (0.02, 0.04);
/// The speed her walk clip was made at.
const WALK_SPEED: f64 = 1.3;
/// How far the clown's jaw swings.
const JAW_WIDE: f64 = 35.0;

/// Her clip and its rate; a change of clip blends, except the first.
fn play(
    witch: &mut Gd<Node3D>,
    anim: &mut Gd<AnimationPlayer>,
    clip: &StringName,
    rate: f64,
    k: &Keys,
) {
    if !anim.has_animation(clip) {
        return;
    }
    #[allow(clippy::cast_possible_truncation)] // the engine's own speed scale
    anim.set_speed_scale(rate as f32);
    let now: StringName = read(witch, &k.clip);
    if now == *clip {
        return;
    }
    let blend = if now.is_empty() { 0.0 } else { 0.25 };
    write(witch, &k.clip, clip.clone());
    anim.play_ex().name(clip).custom_blend(blend).done();
}

/// Her head turned `angle` radians over the pose the clip has just written, cocked as she listens.
#[allow(clippy::cast_possible_truncation)] // the engine's own quaternions
fn turn_head(witch: &Gd<Node3D>, angle: f64, k: &Keys) {
    let Some(mut skeleton) = held::<Skeleton3D>(witch, &k.skeleton) else {
        return;
    };
    let bone: i64 = read(witch, &k.head_bone);
    if bone < 0 {
        return;
    }
    let bone = bone as i32;
    let cock = Quaternion::from_axis_angle(
        Vector3::BACK,
        (read::<f64>(witch, &k.listening) * LISTEN_TILT) as f32,
    );
    let turn = Quaternion::from_axis_angle(Vector3::UP, angle as f32);
    let pose = skeleton.get_bone_pose_rotation(bone);
    skeleton.set_bone_pose_rotation(bone, pose * turn * cock);
}

/// Puts a witch where the clock has her, walking at `speed` (measured when negative). The metres she moved.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
pub(super) fn place(
    witch: &mut Gd<Node3D>,
    at: Vector3,
    facing: f64,
    head: f64,
    delta: f64,
    speed: f64,
) -> f64 {
    KEYS.with(|k| {
        let last: Vector3 = read(witch, &k.last_at);
        let moved = if last == Vector3::INF {
            0.0
        } else {
            f64::from(Vector2::new(at.x - last.x, at.z - last.z).length())
        };
        write(witch, &k.last_at, at);
        witch.set_global_position(at);
        witch.set_rotation(Vector3::new(0.0, facing as f32, 0.0));
        let speed = if speed >= 0.0 {
            speed
        } else if delta > 0.0 {
            moved / delta
        } else {
            0.0
        };
        // A loop that jumps (a house change, a long hitch) is not a stride.
        if moved < 1.0 {
            let stride: f64 = read(witch, &k.stride);
            write(witch, &k.stride, stride + speed * delta);
        }
        if let Some(mut anim) = held::<AnimationPlayer>(witch, &k.anim) {
            let lunge: f64 = read(witch, &k.lunge_left);
            let pace = (speed / WALK_SPEED).clamp(0.6, 1.8);
            if lunge > 0.0 {
                write(witch, &k.lunge_left, lunge - delta);
                play(witch, &mut anim, &k.attack, 1.0, k);
            } else if speed < 0.2 {
                play(witch, &mut anim, &k.idle, 1.0, k);
            } else if read::<f64>(witch, &k.seeing) > 0.5 {
                // Arms up and reaching, legs shambling: she lurches at you.
                play(witch, &mut anim, &k.attack_idle, pace, k);
            } else {
                play(witch, &mut anim, &k.walk, pace, k);
            }
            anim.advance(delta);
            turn_head(witch, head, k);
        }
        if let Some(mut fan) = held::<MeshInstance3D>(witch, &k.fan) {
            fan.set_rotation(Vector3::new(0.0, head as f32, 0.0));
        }
        moved
    })
}

/// Whether she stands listening: the head cocks over a moment and comes back slowly.
pub(super) fn listen(witch: &mut Gd<Node3D>, on: bool, delta: f64) {
    KEYS.with(|k| {
        let (to, rate) = if on { (1.0, 2.5) } else { (0.0, 1.0) };
        let now = move_toward(read(witch, &k.listening), to, delta * rate);
        write(witch, &k.listening, now);
    });
}

/// Whether she sees the local player: the flare comes up fast and dies slowly.
#[allow(clippy::cast_possible_truncation)] // the engine's own light and material numbers
pub(super) fn see(witch: &mut Gd<Node3D>, on: bool, delta: f64) {
    KEYS.with(|k| {
        let (to, rate) = if on { (1.0, 6.0) } else { (0.0, 1.2) };
        let seeing = move_toward(read(witch, &k.seeing), to, delta * rate);
        write(witch, &k.seeing, seeing);
        if let Some(mut fan) = held::<StandardMaterial3D>(witch, &k.fan_material) {
            let mut colour = fan.get_albedo();
            colour.a = lerp(FAN.0, FAN.1, seeing) as f32;
            fan.set_albedo(colour);
        }
        if let Some(mut eyes) = held::<StandardMaterial3D>(witch, &k.eyes_material) {
            eyes.set_emission_energy_multiplier(lerp(EYES.0, EYES.1, seeing) as f32);
        }
        if let Some(mut glow) = held::<OmniLight3D>(witch, &k.glow) {
            glow.set_param(Param::ENERGY, lerp(GLOW.0, GLOW.1, seeing) as f32);
        }
    });
}

/// Turns a clown to `target` (world), its eyes on it with a small jitter, its jaw as `mouth` says.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
pub(super) fn watch(clown: &mut Gd<Node3D>, target: Vector3, delta: f64) {
    KEYS.with(|k| {
        let t = read::<f64>(clown, &k.t) + delta;
        write(clown, &k.t, t);
        let to = target - clown.get_global_position();
        let mut rotation = clown.get_rotation();
        rotation.y = (f64::from(to.x).atan2(f64::from(to.z)) + (t * 0.7).sin() * 0.06) as f32;
        rotation.z = ((t * 1.3).sin() * 0.05) as f32;
        clown.set_rotation(rotation);

        let mut left = read::<f64>(clown, &k.jitter_left) - delta;
        let mut jitter: Vector2 = read(clown, &k.jitter);
        if left <= 0.0
            && let Some(mut rng) = held::<RandomNumberGenerator>(clown, &k.rng)
        {
            let across = rng.randf_range(-1.0, 1.0);
            let up = rng.randf_range(-1.0, 1.0);
            jitter = Vector2::new(across, up) * 0.07;
            left = f64::from(rng.randf_range(0.15, 0.6));
            write(clown, &k.jitter, jitter);
        }
        write(clown, &k.jitter_left, left);

        let rests: Array<Basis> = read(clown, &k.eye_rest);
        for (i, mut eye) in read::<Array<Gd<Node3D>>>(clown, &k.eyes)
            .iter_shared()
            .enumerate()
        {
            let Some(rest) = rests.get(i) else { break };
            let Some(parent) = eye.get_parent_node_3d() else {
                continue;
            };
            let dir = (parent.to_local(target) - eye.get_position()).normalized();
            let look = Basis::looking_at_ex(-dir)
                .done()
                .rotated(Vector3::RIGHT, jitter.y)
                .rotated(Vector3::UP, jitter.x);
            eye.set_basis(look.orthonormalized() * Basis::from_scale(rest.get_scale()));
        }

        let mouth: f64 = read(clown, &k.mouth);
        let open = move_toward(read(clown, &k.mouth_now), mouth, delta * 6.0);
        write(clown, &k.mouth_now, open);
        let jaw: i64 = read(clown, &k.jaw);
        if jaw >= 0
            && let Some(mut skeleton) = held::<Skeleton3D>(clown, &k.skeleton)
        {
            let jaw = jaw as i32;
            let ajar = 0.06 + 0.04 * (t * 2.1).sin();
            let wide = if mouth > 0.0 || open > 0.0 { open } else { 0.0 };
            let angle = JAW_WIDE.to_radians() * wide + ajar * (1.0 - open);
            // The bone's rest is turned (it lies along the head's X); swing about the model's X on top of it.
            let rest = skeleton.get_bone_rest(jaw).basis.get_quaternion();
            skeleton.set_bone_pose_rotation(
                jaw,
                Quaternion::from_axis_angle(Vector3::RIGHT, -angle as f32) * rest,
            );
        }
    });
}

/// How wide the clown's jaw is asked to be.
pub(super) fn mouth(clown: &mut Gd<Node3D>, open: f64) {
    KEYS.with(|k| write(clown, &k.mouth, open));
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchFigure {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWitchFigure {
    #[func]
    fn place(
        &self,
        mut witch: Gd<Node3D>,
        at: Vector3,
        facing: f64,
        head: f64,
        delta: f64,
        speed: f64,
    ) -> f64 {
        crate::calls::hit("GSSimWitchFigure.place");
        place(&mut witch, at, facing, head, delta, speed)
    }

    #[func]
    fn set_listening(&self, mut witch: Gd<Node3D>, on: bool, delta: f64) {
        crate::calls::hit("GSSimWitchFigure.set_listening");
        listen(&mut witch, on, delta);
    }

    #[func]
    fn set_seeing(&self, mut witch: Gd<Node3D>, on: bool, delta: f64) {
        crate::calls::hit("GSSimWitchFigure.set_seeing");
        see(&mut witch, on, delta);
    }

    #[func]
    fn watch(&self, mut clown: Gd<Node3D>, target: Vector3, delta: f64) {
        crate::calls::hit("GSSimWitchFigure.watch");
        watch(&mut clown, target, delta);
    }
}
