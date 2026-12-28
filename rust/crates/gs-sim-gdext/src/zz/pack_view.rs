//! The frame of a pack's own monster (zz-mutants): the jetpack mutant, the parasite host and the oil monster. The
//! view's script builds the body and answers the limb cuts; everything that changes by the frame lives here.

use std::f64::consts::{PI, TAU};

use godot::builtin::{AnyArray, EulerOrder};
use godot::classes::{AnimationPlayer, Node3D, Skeleton3D};
use godot::prelude::*;

use super::view_clips::anim;

/// The ground speed at which the mutant's walk and run clips keep a standing foot put, m/s.
const WALK_PACE: f64 = 1.61;
const RUN_PACE: f64 = 4.84;
/// The mutant starts to run above the first and walks again below the second.
const RUN_ABOVE: f64 = 3.6;
const RUN_BELOW: f64 = 3.1;
/// The speed the oil monster's slide clip was made at.
const SLIDE_SPEED: f64 = 3.0;
const COLLAPSED: &str = "gs_npc_collapsed_bones";

const MUTANT_BONES: [&str; 9] = [
    "Hips",
    "Spine",
    "LegL",
    "LegR",
    "ArmL",
    "ArmR",
    "ShoulderL",
    "ShoulderR",
    "Head",
];
const HIPS: usize = 0;
const SPINE: usize = 1;
const LEG_L: usize = 2;
const LEG_R: usize = 3;
const ARM_L: usize = 4;
const ARM_R: usize = 5;
const SHOULDER_L: usize = 6;
const SHOULDER_R: usize = 7;
const HEAD: usize = 8;

/// The host's bones are named `mixamorig_<name>_<number>`.
const HOST_BONES: [&str; 14] = [
    "Hips",
    "Spine",
    "Spine1",
    "Neck",
    "Head",
    "LeftArm",
    "RightArm",
    "LeftForeArm",
    "RightForeArm",
    "LeftUpLeg",
    "RightUpLeg",
    "LeftLeg",
    "RightLeg",
    "JawDowm",
];

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Mutant,
    Host,
    Oil,
}

/// A bone and what turns it: its rest rotation, and for the host its parent's rest in the model's space.
struct Bone {
    index: i32,
    rest: Quaternion,
    basis: Basis,
    parent: Basis,
}

struct Rig {
    style: Style,
    view: Gd<Node3D>,
    model: Gd<Node3D>,
    skeleton: Option<Gd<Skeleton3D>>,
    player: Option<Gd<AnimationPlayer>>,
    thruster: Option<Gd<Node3D>>,
    bones: Vec<Option<Bone>>,
    /// How far the model is raised to stand on the ground.
    lift: f64,
}

fn rotation(basis: Basis) -> Quaternion {
    basis.orthonormalized().get_quaternion()
}

fn bones_of(skeleton: &Gd<Skeleton3D>, style: Style) -> Vec<Option<Bone>> {
    let all: Vec<String> = (0..skeleton.get_bone_count())
        .map(|i| skeleton.get_bone_name(i).to_string())
        .collect();
    let bone = |at: Option<usize>| {
        let index = at? as i32;
        let above = skeleton.get_bone_parent(index);
        let basis = skeleton.get_bone_rest(index).basis;
        Some(Bone {
            index,
            rest: rotation(basis),
            basis,
            parent: if above >= 0 {
                skeleton.get_bone_global_rest(above).basis
            } else {
                Basis::IDENTITY
            },
        })
    };
    match style {
        Style::Mutant => MUTANT_BONES
            .iter()
            .map(|name| bone(all.iter().position(|n| n == name)))
            .collect(),
        Style::Host => HOST_BONES
            .iter()
            .map(|name| {
                let head = format!("mixamorig_{name}_");
                bone(all.iter().position(|n| n.starts_with(&head)))
            })
            .collect(),
        Style::Oil => Vec::new(),
    }
}

impl Rig {
    fn turn(&mut self, bone: usize, axis: Vector3, angle: f64) {
        if let (Some(skeleton), Some(Some(b))) = (self.skeleton.as_mut(), self.bones.get(bone)) {
            let q = b.rest * Quaternion::from_axis_angle(axis, angle as f32);
            skeleton.set_bone_pose_rotation(b.index, q);
        }
    }

    /// Turns a bone by `euler`, in the model's space, off its rest.
    fn turn_model(&mut self, bone: usize, x: f64, y: f64, z: f64) {
        if let (Some(skeleton), Some(Some(b))) = (self.skeleton.as_mut(), self.bones.get(bone)) {
            let d = Basis::from_euler(EulerOrder::YXZ, Vector3::new(x as f32, y as f32, z as f32));
            let q = rotation(b.parent.inverse() * d * b.parent * b.basis);
            skeleton.set_bone_pose_rotation(b.index, q);
        }
    }

    fn pitch(&mut self, x: f64) {
        let mut turned = self.model.get_rotation();
        if turned.x != x as f32 {
            turned.x = x as f32;
            self.model.set_rotation(turned);
        }
    }

    fn raise(&mut self, y: f64) {
        let mut at = self.model.get_position();
        at.y = y as f32;
        self.model.set_position(at);
    }

    /// Shot-off parts stay shrunk away whatever the pose says.
    fn collapse(&mut self) {
        let Some(skeleton) = self.skeleton.as_mut() else {
            return;
        };
        if !skeleton.has_meta(COLLAPSED) {
            return;
        }
        let gone = skeleton.get_meta(COLLAPSED);
        let Ok(gone) = gone.try_to::<AnyArray>().map(crate::any_dict::array) else {
            return;
        };
        for bone in gone.iter_shared() {
            if let Ok(bone) = bone.try_to_relaxed::<i64>() {
                skeleton.set_bone_pose_scale(bone as i32, Vector3::ONE * 0.001);
            }
        }
    }
}

/// One pack monster's frame state and the nodes it moves.
#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub(crate) struct GSSimPackView {
    rig: Option<Rig>,
    /// Seconds since death; negative while it lives.
    #[init(val = -1.0)]
    dead_t: f64,
    phase: f64,
    swing: f64,
    jolt: f64,
    hit_t: f64,
    speed: f64,
    last_at: Option<Vector3>,
    frame: i64,
    clip: &'static str,
    pack_gone: bool,
    throttle: f64,
}

#[godot_api]
impl GSSimPackView {
    /// Takes over the frames of [param view]. [param style] is `mutant`, `parasite_host` or `oil_monster`; a style this
    /// library does not know, or a model with no bones, is left standing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn bind(
        &mut self,
        view: Gd<Node3D>,
        style: StringName,
        model: Gd<Node3D>,
        skeleton: Option<Gd<Skeleton3D>>,
        player: Option<Gd<AnimationPlayer>>,
        thruster: Option<Gd<Node3D>>,
        lift: f64,
    ) {
        crate::calls::hit("GSSimPackView.bind");
        let style = match style.to_string().as_str() {
            "mutant" => Style::Mutant,
            "parasite_host" => Style::Host,
            "oil_monster" => Style::Oil,
            _ => return,
        };
        let bones = skeleton
            .as_ref()
            .map(|s| bones_of(s, style))
            .unwrap_or_default();
        self.rig = Some(Rig {
            style,
            view,
            model,
            skeleton,
            player,
            thruster,
            bones,
            lift,
        });
    }

    /// Draws one frame outside the crowd, as a killcam does.
    #[func]
    fn present(&mut self, delta: f64, anim: i64) {
        crate::calls::hit("GSSimPackView.present");
        self.draw(delta, anim);
    }

    /// A hit it shows.
    #[func]
    fn flinch(&mut self) {
        crate::calls::hit("GSSimPackView.flinch");
        match self.rig.as_ref().map(|rig| rig.style) {
            Some(Style::Mutant) => {
                self.jolt = 1.0;
                self.hit_t = 0.45;
            }
            Some(Style::Host) => self.hit_t = 0.45,
            Some(Style::Oil) if self.dead_t < 0.0 => {
                self.hit_t = 0.4;
                self.clip = "";
            }
            _ => {}
        }
    }

    #[func]
    fn die(&mut self) {
        crate::calls::hit("GSSimPackView.die");
        self.fall();
    }

    /// Stands the host up again; the others keep their death.
    #[func]
    fn restore(&mut self) {
        crate::calls::hit("GSSimPackView.restore");
        if let Some(rig) = self.rig.as_mut().filter(|rig| rig.style == Style::Host) {
            rig.pitch(0.0);
            self.dead_t = -1.0;
        }
    }

    /// The jetpack was shot off, or is back.
    #[func]
    fn pack_lost(&mut self, gone: bool) {
        crate::calls::hit("GSSimPackView.pack_lost");
        self.pack_gone = gone;
    }
}

impl GSSimPackView {
    fn fall(&mut self) {
        if self.dead_t >= 0.0 {
            return;
        }
        let Some(rig) = self.rig.as_mut() else {
            return;
        };
        if rig.style == Style::Oil {
            let Some(player) = rig.player.as_mut() else {
                return;
            };
            self.clip = "die";
            player.set_speed_scale(1.0);
            player.play_ex().name("die").custom_blend(0.1).done();
        }
        self.dead_t = 0.0;
    }

    pub(super) fn draw(&mut self, delta: f64, anim: i64) {
        let Some(rig) = self.rig.as_ref() else {
            return;
        };
        let style = rig.style;
        self.frame += 1;
        let at = rig.view.get_global_position();
        if let Some(last) = self.last_at
            && delta > 0.0
        {
            let moved = f64::from(Vector2::new(at.x - last.x, at.z - last.z).length()) / delta;
            self.speed += (moved - self.speed) * (delta * 8.0).clamp(0.0, 1.0);
        }
        self.last_at = Some(at);
        if anim == anim::DEAD {
            self.fall();
        }
        let Some(mut rig) = self.rig.take() else {
            return;
        };
        match style {
            Style::Mutant => self.mutant(&mut rig, delta, anim),
            Style::Host => self.host(&mut rig, delta, anim),
            Style::Oil => self.oil(&mut rig, delta, anim),
        }
        self.rig = Some(rig);
    }

    fn burn(&mut self, rig: &mut Rig, throttle: f64) {
        if self.throttle != throttle
            && let Some(thruster) = rig.thruster.as_mut()
        {
            self.throttle = throttle;
            thruster.set("throttle", &throttle.to_variant());
        }
    }

    fn mutant(&mut self, rig: &mut Rig, delta: f64, anim: i64) {
        if self.dead_t >= 0.0 {
            self.dead_t += delta;
            self.burn(rig, 0.0);
            if let Some(player) = rig.player.as_mut() {
                if player.get_current_animation().to_string() != "death" {
                    player.set_speed_scale(1.0);
                    player.play_ex().name("death").custom_blend(0.1).done();
                }
                return;
            }
            let fall = (self.dead_t / 1.1).clamp(0.0, 1.0);
            rig.pitch(-PI * 0.5 * fall * fall);
            rig.raise(0.5 * fall);
            return;
        }
        self.jolt = (self.jolt - delta * 4.0).max(0.0);
        self.hit_t = (self.hit_t - delta).max(0.0);
        if rig.player.is_some() && self.mutant_clip(rig, anim) {
            rig.model.set_position(Vector3::ZERO);
            rig.pitch(0.0);
            self.burn(rig, 0.0);
        } else {
            self.mutant_pose(rig, delta, anim);
        }
        rig.collapse();
    }

    /// Plays the clip for the state; false when code poses it (the jetpack and gun moves).
    fn mutant_clip(&mut self, rig: &mut Rig, anim: i64) -> bool {
        let Some(player) = rig.player.as_mut() else {
            return false;
        };
        let now = player.get_current_animation().to_string();
        let clip = match anim {
            anim::FLY | anim::CHARGE_UP | anim::DIVE | anim::SLAM | anim::ZAP => {
                if player.is_playing() {
                    player.stop();
                }
                return false;
            }
            anim::ATTACK | anim::STRIKE_DOWN => "attack",
            anim::STAGGER => "hit",
            _ if self.hit_t > 0.0 => "hit",
            _ if self.speed > if now == "run" { RUN_BELOW } else { RUN_ABOVE } => "run",
            _ if self.speed > 0.25 => "walk",
            _ => "idle",
        };
        if now != clip {
            let stride = |name: &str| name == "walk" || name == "run";
            // Walk to run and back keeps the same foot down.
            let share = (stride(&now) && stride(clip)).then(|| {
                player.get_current_animation_position()
                    / player.get_current_animation_length().max(0.001)
            });
            player.play_ex().name(clip).custom_blend(0.12).done();
            if let Some(share) = share {
                let to = share * player.get_current_animation_length();
                player.seek(to);
            }
        }
        let rate = match clip {
            "walk" => (self.speed / WALK_PACE).clamp(0.3, 2.2),
            "run" => (self.speed / RUN_PACE).clamp(0.6, 1.6),
            _ => 1.0,
        };
        player.set_speed_scale(rate as f32);
        true
    }

    fn mutant_pose(&mut self, rig: &mut Rig, delta: f64, anim: i64) {
        const R: Vector3 = Vector3::RIGHT;
        self.phase += delta * self.speed.clamp(0.0, 6.0) * 1.9;
        let walk = (self.speed / 2.0).clamp(0.0, 1.0);
        let s = self.phase.sin();
        let airborne = matches!(anim, anim::FLY | anim::CHARGE_UP | anim::DIVE);
        let stride = if airborne { 0.0 } else { 0.55 * s * walk };
        let mut pitch = 0.0;
        let mut at = Vector3::new(0.0, (0.05 * s.abs() * walk) as f32, 0.0);
        let mut throttle = 0.0;

        rig.turn(HIPS, R, 0.0);
        rig.turn(SPINE, R, 0.04 * s * walk);
        rig.turn(LEG_L, R, stride);
        rig.turn(LEG_R, R, -stride);
        rig.turn(ARM_L, R, -0.4 * s * walk);
        rig.turn(ARM_R, R, 0.4 * s * walk);
        rig.turn(SHOULDER_L, R, 0.0);
        rig.turn(SHOULDER_R, R, 0.0);
        rig.turn(HEAD, R, -0.35 * self.jolt);

        match anim {
            anim::ATTACK | anim::STRIKE_DOWN => {
                self.swing = (self.swing + delta).rem_euclid(1.0);
                let arc = (self.swing * PI).sin();
                rig.turn(ARM_R, R, -2.1 * arc);
                rig.turn(SPINE, Vector3::UP, 0.4 * arc);
            }
            anim::ZAP => {
                rig.turn(SHOULDER_L, R, -1.3);
                rig.turn(SHOULDER_R, R, -1.3);
            }
            anim::FLY => {
                throttle = 0.8;
                rig.turn(SPINE, R, 0.25);
                rig.turn(LEG_L, R, 0.4);
                rig.turn(LEG_R, R, 0.3);
            }
            anim::CHARGE_UP => {
                throttle = 1.0;
                rig.turn(ARM_L, R, -2.6);
                rig.turn(ARM_R, R, -2.6);
                at.x = ((self.frame as f64 * 1.7).sin() * 0.05) as f32;
            }
            anim::DIVE => {
                throttle = 1.0;
                pitch = -1.2;
                rig.turn(ARM_L, R, -3.0);
                rig.turn(ARM_R, R, -3.0);
            }
            anim::SLAM => {
                rig.turn(SPINE, R, 0.7);
                rig.turn(ARM_L, R, 0.8);
                rig.turn(ARM_R, R, 0.8);
                at.y = -0.25;
            }
            _ => {}
        }
        rig.pitch(pitch);
        rig.model.set_position(at);
        if self.pack_gone {
            self.burn(rig, 0.0);
            return;
        }
        self.burn(rig, throttle);
        if let Some(thruster) = rig.thruster.as_mut() {
            let mut turned = thruster.get_rotation();
            turned.x = if anim == anim::DIVE { -0.5 } else { 0.0 };
            thruster.set_rotation(turned);
        }
    }

    fn host(&mut self, rig: &mut Rig, delta: f64, anim: i64) {
        self.hit_t = (self.hit_t - delta).max(0.0);
        if self.dead_t >= 0.0 {
            self.dead_t += delta;
            let t = (self.dead_t / 1.2).clamp(0.0, 1.0);
            self.host_pose(rig, false, false, None);
            rig.pitch(-PI * 0.5 * t * t);
            rig.raise(rig.lift + 0.25 * t * t);
            return;
        }
        let moving = self.speed > 0.25;
        let rate = if moving { self.speed * 1.1 } else { 0.6 };
        self.phase = (self.phase + delta * rate).rem_euclid(TAU);
        let attacking = matches!(anim, anim::ATTACK | anim::STRIKE_DOWN);
        self.swing = if attacking {
            (self.swing + delta / 0.9).rem_euclid(1.0)
        } else {
            0.0
        };
        let arc = attacking.then(|| (self.swing * PI).sin());
        self.host_pose(rig, moving, self.speed > 3.4, arc);
    }

    /// Arms hang forward as a corpse's do, the legs swing with the stride, the head lolls. `swing` is how far through a
    /// blow it is.
    fn host_pose(&self, rig: &mut Rig, moving: bool, running: bool, swing: Option<f64>) {
        let s = self.phase.sin();
        let half = (self.phase * 0.5).sin();
        let (amp, lean) = match (running, moving) {
            (true, _) => (0.9, 0.35),
            (_, true) => (0.55, 0.18),
            _ => (0.0, 0.1),
        };
        let flinch = self.hit_t / 0.45;
        let arc = swing.unwrap_or(0.0);
        let raise = -1.1 - if running { 0.4 } else { 0.0 } - 0.9 * arc;
        let sway = 0.3 * s * amp;
        // In the order of HOST_BONES. The arms go from the T pose down to the sides (Z), then up in front (X).
        let turns = [
            (0.0, 0.12 * s * amp, 0.0),
            (lean + 0.1 * flinch, -0.15 * s * amp, 0.0),
            (lean * 0.5, 0.1 * s * amp, 0.0),
            (-lean * 0.4 + 0.12 * half, 0.0, 0.0),
            (0.08 * half, 0.15 * s, 0.1 * flinch),
            (raise + sway, 0.0, -1.35),
            (raise - sway, 0.0, 1.35),
            (-0.5 - 0.5 * arc, 0.0, 0.0),
            (-0.5 - 0.5 * arc, 0.0, 0.0),
            (-0.8 * amp * s, 0.0, 0.0),
            (0.8 * amp * s, 0.0, 0.0),
            (0.7 * amp * s.max(0.0), 0.0, 0.0),
            (0.7 * amp * (-s).max(0.0), 0.0, 0.0),
            (swing.map_or(0.1, |arc| 0.5 * arc), 0.0, 0.0),
        ];
        for (bone, (x, y, z)) in turns.into_iter().enumerate() {
            rig.turn_model(bone, x, y, z);
        }
        rig.raise(rig.lift + s.abs() * 0.04 * amp);
    }

    fn oil(&mut self, rig: &mut Rig, delta: f64, anim: i64) {
        let Some(player) = rig.player.as_mut() else {
            return;
        };
        if self.dead_t >= 0.0 {
            self.dead_t += delta;
            player.advance(delta);
            return;
        }
        self.hit_t = (self.hit_t - delta).max(0.0);
        let (clip, rate) = match anim {
            _ if self.hit_t > 0.0 => ("flinch", 1.0),
            anim::SPIT => ("mouth_open", 1.0),
            anim::EAT | anim::ATTACK | anim::STRIKE_DOWN => ("bite", 1.0),
            _ if self.speed > 0.3 => ("slide", (self.speed / SLIDE_SPEED).clamp(0.4, 2.0)),
            _ => ("idle", 1.0),
        };
        if clip != self.clip {
            self.clip = clip;
            player.play_ex().name(clip).custom_blend(0.2).done();
        }
        player.set_speed_scale(rate as f32);
        player.advance(delta);
    }
}
