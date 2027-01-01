//! One zombie on screen: what its moment asks for, the clip it plays and the pose laid over it.
//!
//! The script builds the model and answers the events (gibs, fire, the shield); every frame is
//! here.

pub(crate) mod build;
#[cfg(feature = "npc_limbs")]
pub(crate) mod cuts;
pub(crate) mod events;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{AnimationPlayer, BoneAttachment3D, MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_present::{TIER_LOD_FAR, TIER_LOD_FARTHEST, TIER_MASK, TIER_OFF};
use gs_sim_zombie::legs::Look;
use gs_sim_zombie::shamble::Numbers;

use super::corpse_floor::CorpseFloor;
use super::shield::Shield;
use super::view_clips::{self as clips, Clip};
use super::view_motion::{Death, Motion, Reaction, Shape};
use super::view_pose::{Built, Rig, fade_flinch};

/// The flags the script draws: burning, enraged, startled.
const DRAWN_FLAGS: i64 = 1 | 2 | 8;
/// How long a clip takes to blend into the next.
const BLEND: f64 = 0.15;
/// Spreads the start of the looping clips over the variants.
const GOLDEN: f64 = 0.618_034;
/// How far a body drags itself between two pools.
const TRAIL_STEP: f32 = 0.8;
/// How long after dying a body has stopped moving, seconds: its place on the floor is kept from then on.
const CORPSE_RESTS: f64 = 6.0;
const UNKNOWN: i64 = -1;
/// The bit of a code for a body too far off for a shadow.
const NO_SHADOW: i64 = 8;

/// What a frame asks of the script once the view is let go.
#[derive(Default)]
struct Asks {
    trail: Option<Vector3>,
    flags: Option<i64>,
}

/// One zombie's drawing.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieView {
    m: Motion,
    rig: Option<Rig>,
    /// The flags drawn last.
    #[init(val = UNKNOWN)]
    flags: i64,
    trail_from: Option<Vector3>,
    /// The shield it carries, if any.
    shield: Option<Shield>,
    /// What keeps a dead body on the floor: measured on its first frame down.
    floor: Option<CorpseFloor>,
}

fn number(d: &VarDictionary, key: &str, or: f64) -> f64 {
    d.get(key).map_or(or, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
            .unwrap_or(or)
    })
}

fn within(d: &VarDictionary, key: &str) -> VarDictionary {
    d.get(key)
        .map(|v| {
            v.try_to::<AnyDictionary>()
                .map_or_else(|_| VarDictionary::new(), crate::any_dict::read)
        })
        .unwrap_or_default()
}

fn name_of(v: &Variant) -> StringName {
    v.try_to::<StringName>()
        .or_else(|_| v.try_to::<GString>().map(|s| StringName::from(&s)))
        .unwrap_or_default()
}

fn scales(d: &AnyDictionary) -> Vec<(i32, Vector3)> {
    crate::any_dict::read(d.clone())
        .iter_shared()
        .filter_map(|(bone, size)| {
            Some((
                bone.try_to::<i64>().ok()? as i32,
                size.try_to::<Vector3>().ok()?,
            ))
        })
        .collect()
}

fn numbers_of(look: &VarDictionary, shamble: &VarDictionary) -> Numbers {
    Numbers {
        stoop: number(shamble, "stoop", 0.2),
        head: number(shamble, "head", 0.3),
        arms: number(shamble, "arms", -0.4),
        hang: number(shamble, "hang", -1.2),
        trail: number(shamble, "trail", 0.5),
        sway: number(shamble, "sway", 0.14),
        hip: number(shamble, "hip", 0.12),
        lurch: number(shamble, "lurch", 0.3),
        tuck: number(look, "tuck", 0.0),
    }
}

/// How many frames apart a body coded `code` is posed.
fn every_of(code: i64, off: i64) -> i64 {
    if code < 0 {
        return 1;
    }
    match code & i64::from(TIER_MASK) {
        t if t == i64::from(TIER_OFF) => off.max(1),
        t if t == i64::from(TIER_LOD_FARTHEST) => 4,
        t if t == i64::from(TIER_LOD_FAR) => 2,
        _ => 1,
    }
}

fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

impl GSSimZombieView {
    pub(crate) fn velocity(&self) -> Vector3 {
        self.m.velocity
    }
    /// Plays `want`, blending out of what plays now.
    fn play(m: &mut Motion, rig: &mut Rig, want: Clip) {
        if m.clip == Some(want) || !rig.clips.has(want) {
            return;
        }
        let (path, named_hit, named_ual) = {
            let row = &rig.clips.rows[want];
            let name = row.name.to_string();
            (
                row.path.clone(),
                name.starts_with("ual_hit"),
                name.starts_with("ual_"),
            )
        };
        let loops = clips::loops(want);
        let hit_ends = loops
            && m.clip
                .is_some_and(|old| rig.clips.rows[old].name.to_string().starts_with("ual_hit"));
        // A flinch is played over a stride: the stride goes on from where it was.
        let leaving = if named_hit && m.clip.is_some() {
            rig.anim.get_current_animation_position()
                / rig.anim.get_current_animation_length().max(0.01)
        } else {
            m.resume_phase
        };
        m.resume_phase = leaving;
        m.clip = Some(want);
        rig.anim.play_ex().name(&path).custom_blend(BLEND).done();
        let length = rig.anim.get_current_animation_length();
        let start = if !loops {
            Some(0.0)
        } else if m.running && want != clips::ATTACK_RUN {
            Some(m.clip_phase() * length)
        } else if hit_ends {
            Some(m.resume_phase * length)
        } else if named_ual {
            Some((m.variant as f64 * GOLDEN).rem_euclid(1.0) * length)
        } else {
            None
        };
        if let Some(start) = start {
            rig.anim.seek_ex(start).update(true).done();
        }
    }

    fn advance(m: &Motion, rig: &mut Rig) {
        let Some(clip) = m.clip else { return };
        let length = rig.anim.get_current_animation_length();
        let at = rig.anim.get_current_animation_position();
        let step = m.owed * m.want_rate;
        // A clip that ends holds its last frame.
        if !clips::loops(clip) && at + step >= length - 0.01 {
            rig.anim
                .seek_ex((length - 0.01).max(0.0))
                .update(true)
                .done();
        } else if m.running && clip != clips::ATTACK_RUN {
            rig.anim.advance(m.stride_advance(at, length));
        } else {
            rig.anim.advance(step);
        }
    }

    /// Carries a dying body: thrown, crumpled or pitched over.
    fn fall(m: &mut Motion, rig: &mut Rig, delta: f64) {
        let clip = m.clip;
        let Some(d) = m.death.as_mut() else { return };
        d.t += delta;
        let flat = Vector3::new(d.push.x, 0.0, d.push.z);
        let length = f64::from(flat.length());
        let strength = length.clamp(0.0, 3.0);
        let away = if length > 0.01 {
            flat.normalized()
        } else {
            Vector3::ZERO
        };
        let from_yaw = f64::from(
            d.from
                .basis
                .orthonormalized()
                .get_euler_with(EulerOrder::YXZ)
                .y,
        );
        let mut turned = rig.owner.get_rotation();
        turned.y = godot::global::lerp_angle(from_yaw, d.yaw_to, unit(d.t / 0.2)) as f32;
        rig.owner.set_rotation(turned);

        let origin = d.from.origin;
        let (at, rate) = match d.reaction {
            Reaction::PowerLaunch | Reaction::HeadshotLaunch => {
                let hard = matches!(d.reaction, Reaction::PowerLaunch);
                let (air, reach, rise) = if hard {
                    (0.55, 2.6, 0.9)
                } else {
                    (0.3, 1.1, 0.35)
                };
                let f = unit(d.t / air);
                let along = reach * strength.max(0.6) * (1.0 - (1.0 - f) * (1.0 - f));
                let up = 4.0 * rise * f * (1.0 - f);
                (origin + away * along as f32 + Vector3::UP * up as f32, None)
            }
            Reaction::Crumple => (
                origin + away * (0.15 * unit(d.t / 0.4)) as f32,
                Some(if clip == Some(clips::DEATH) {
                    0.75
                } else {
                    1.0
                }),
            ),
            Reaction::FacePlant => (origin + away * (0.5 * unit(d.t / 0.35)) as f32, Some(1.5)),
            Reaction::Limp => (origin + away * (0.35 * unit(d.t / 0.3)) as f32, None),
        };
        rig.owner.set_position(at);
        if let Some(rate) = rate {
            rig.anim.set_speed_scale(rate);
        }
    }

    fn step(&mut self, delta: f64, a: i64, flags: i64, code: i64, off_every: i64) -> Asks {
        let mut asks = Asks::default();
        let Some(rig) = self.rig.as_mut().filter(|r| r.alive()) else {
            return asks;
        };
        let m = &mut self.m;
        m.choose(a, delta, &rig.clips, &rig.legs);
        if m.drags
            && m.speed >= 0.25
            && let Some(at) = m.last_at
            && self
                .trail_from
                .is_none_or(|from| from.distance_to(at) > TRAIL_STEP)
        {
            self.trail_from = Some(at);
            asks.trail = Some(at);
        }
        Self::play(m, rig, m.want);

        if code >= 0 {
            let shadowed = code & NO_SHADOW == 0;
            if shadowed != rig.shadowed {
                rig.shadowed = shadowed;
                if let Some(mesh) = rig.mesh.as_mut().filter(|n| n.is_instance_valid()) {
                    mesh.set_cast_shadows_setting(if shadowed {
                        ShadowCastingSetting::ON
                    } else {
                        ShadowCastingSetting::OFF
                    });
                }
            }
        }

        m.owed += delta;
        fade_flinch(m, delta);
        let dead = Motion::dead(a);
        if dead {
            m.dead_for = m.dead_for.max(0.0) + delta;
            Self::fall(m, rig, delta);
        }
        if (m.frame + (m.variant & 3)) % every_of(code, off_every) == 0 {
            Self::advance(m, rig);
            m.owed = 0.0;
            rig.pose(m, a);
            if !dead && let Some(shield) = &mut self.shield {
                shield.hold();
            }
            if dead && let Some(death) = &m.death {
                if self.floor.is_none() {
                    self.floor = CorpseFloor::new(&rig.owner, &rig.skeleton);
                }
                if let Some(floor) = &mut self.floor {
                    floor.settle(
                        death.from.origin.y - rig.owner.get_position().y,
                        m.dead_for > CORPSE_RESTS,
                    );
                }
            }
        }
        let shown = flags & DRAWN_FLAGS;
        if shown != self.flags {
            self.flags = shown;
            asks.flags = Some(flags);
        }
        asks
    }
}

/// Draws one frame of `view`. `owner` is its node; its script answers what only it can do.
pub(crate) fn present_one(
    view: &Gd<GSSimZombieView>,
    delta: f64,
    a: i64,
    flags: i64,
    code: i64,
    off_every: i64,
) {
    let (mut owner, falls, variant) = {
        let mut view = view.clone();
        let mut v = view.bind_mut();
        let v = &mut *v;
        let Some(rig) = v.rig.as_ref().filter(|r| r.alive()) else {
            return;
        };
        let owner = rig.owner.clone();
        v.m.frame += 1;
        v.m.shown += delta;
        v.m.track(owner.get_global_position(), delta, &rig.legs);
        (owner, Motion::dead(a) && v.m.death.is_none(), v.m.variant)
    };
    if falls {
        events::fall(
            false,
            &mut owner,
            view,
            StringName::from("limp"),
            Vector3::ZERO,
            variant,
        );
    }
    let asks = view
        .clone()
        .bind_mut()
        .step(delta, a, flags, code, off_every);
    if let Some(at) = asks.trail {
        events::trail(false, &mut owner, at);
    }
    if let Some(flags) = asks.flags {
        events::flags(false, &mut owner, flags);
    }
}

#[godot_api]
impl GSSimZombieView {
    #[constant]
    const API: i64 = 1;

    /// Takes a freshly built model. [param look] is the look's own dictionary; [param shape_bones] and
    /// [param dead_bones] hold each bent bone's scale, alive and dead.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn bind_model(
        &mut self,
        owner: Gd<Node3D>,
        skeleton: Gd<Skeleton3D>,
        player: Gd<AnimationPlayer>,
        mesh: Option<Gd<MeshInstance3D>>,
        look: AnyDictionary,
        kind: StringName,
        variant: i64,
        scale: f64,
        shape_bones: AnyDictionary,
        dead_bones: AnyDictionary,
    ) {
        crate::calls::hit("GSSimZombieView.bind_model");
        let look = crate::any_dict::read(look);
        let shamble = within(&look, "shamble");
        let gait = within(&look, "gait");
        let kind = kind.to_string();
        let common = kind == "common";
        let height = number(&look, "height", 1.75);
        let mut rig = Rig::new(
            owner,
            skeleton,
            player.clone(),
            mesh,
            Built {
                look: Look {
                    height,
                    run_duty: number(&look, "run_duty", 0.0),
                    run_stride: number(&look, "run_stride", 1.0),
                    limited: !common,
                },
                numbers: numbers_of(&look, &shamble),
            },
        );
        rig.shape_scales = scales(&shape_bones);
        rig.dead_scales = scales(&dead_bones);

        let overrides = within(&look, "clips");
        let mut lunges = false;
        let mut swaps = Vec::new();
        for (from, to) in overrides.iter_shared() {
            let (from, to) = (name_of(&from), name_of(&to));
            lunges |= from == "attack" && to == "crawl";
            swaps.push((rig.clips.add(&player, &from), rig.clips.add(&player, &to)));
        }
        let walks_crawling = swaps.contains(&(clips::WALK, clips::CRAWL));
        let long_arms = number(&within(&look, "bones"), "UpperArm.L*", 1.0) >= 1.2;
        self.m.shape = Shape {
            height,
            scale,
            common,
            rider: kind == "rider",
            strangler: kind == "strangler",
            ram: kind == "ram",
            shamble_below: number(&gait, "shamble_below", 2.7),
            run_from: number(&gait, "run_from", 3.1),
            cadence: number(&shamble, "cadence", 1.0),
            swing: number(&shamble, "swing", 0.4),
            run_lean: number(&look, "run_lean", 0.0),
            hunch: number(&look, "hunch", 0.0),
            swaps,
            walks_crawling,
            lunges,
            long_arms,
        };
        self.m.variant = variant;
        self.m.clip = None;
        self.flags = UNKNOWN;
        self.trail_from = None;
        self.floor = None;
        self.shield = None;
        Self::play(&mut self.m, &mut rig, clips::IDLE);
        self.rig = Some(rig);
    }

    /// Lets the model go; frames do nothing until the next one is bound.
    #[func]
    fn unbind_model(&mut self) {
        crate::calls::hit("GSSimZombieView.unbind_model");
        self.rig = None;
        self.floor = None;
        self.shield = None;
    }

    /// The body bound carries the shield hung on [param mount], its middle held at [param centre]. Call after
    /// [method bind_model].
    #[func]
    fn set_shield(&mut self, mount: Gd<BoneAttachment3D>, centre: Vector3) {
        crate::calls::hit("GSSimZombieView.set_shield");
        let Some(rig) = &self.rig else { return };
        let unit = self.m.shape.scale.max(0.01) as f32;
        self.shield = Shield::new(rig.owner.clone(), rig.skeleton.clone(), mount, unit, centre);
        if let Some(shield) = &mut self.shield {
            shield.hold();
        }
    }

    /// Which of the attacks this kind plays.
    #[func]
    fn set_attack_anim(&mut self, attack: i64) {
        crate::calls::hit("GSSimZombieView.set_attack_anim");
        self.m.attack_anim = attack;
    }

    /// Draws one frame outside the crowd: a killcam's ghost, or a pack's view that adds to it. [param code] is the
    /// crowd's code for the body, -1 for full cost; [param off_every] is how many frames apart one off screen is posed.
    #[func(gd_self)]
    fn present(this: Gd<Self>, delta: f64, anim: i64, flags: i64, code: i64, off_every: i64) {
        crate::calls::hit("GSSimZombieView.present");
        present_one(&this, delta, anim, flags, code, off_every);
    }

    /// Starts the fall [param reaction] names from where the body stands.
    #[func]
    fn die(
        &mut self,
        reaction: StringName,
        push: Vector3,
        seed: i64,
        from: Transform3D,
        yaw_to: f64,
    ) {
        crate::calls::hit("GSSimZombieView.die");
        self.m.flinch = 0.0;
        self.m.down_left = 0.0;
        self.m.death = Some(Death {
            reaction: Reaction::named(&reaction.to_string()),
            push,
            seed,
            region: self.m.last_region,
            yaw_to,
            from,
            t: 0.0,
        });
    }

    #[func]
    pub(crate) fn flinch(&mut self, side: f64, head: bool, region: i64) {
        crate::calls::hit("GSSimZombieView.flinch");
        if let Some(rig) = &self.rig {
            self.m.hit(side, head, region, &rig.clips);
        }
    }

    /// A limb came off: a body that lost a leg crawls.
    #[func]
    fn limb_gone(&mut self, limb: StringName) {
        crate::calls::hit("GSSimZombieView.limb_gone");
        if limb.to_string().starts_with("leg") {
            self.m.legs_gone += 1;
        }
    }

    #[func]
    fn set_legs_gone(&mut self, gone: i64) {
        crate::calls::hit("GSSimZombieView.set_legs_gone");
        self.m.legs_gone = gone;
    }

    /// The pose overrides of [param anim] over the bones as they stand, no clip advance; for a suite.
    #[func]
    fn pose_over(&mut self, anim: i64) {
        crate::calls::hit("GSSimZombieView.pose_over");
        let Some(rig) = self.rig.as_mut().filter(|r| r.alive()) else {
            return;
        };
        rig.pose(&mut self.m, anim);
    }

    /// What an outside tool or a suite asks about the frame, by name; nil for a name it has not.
    #[func]
    fn read(&self, what: StringName) -> Variant {
        crate::calls::hit("GSSimZombieView.read");
        let m = &self.m;
        let clip = |c: Option<Clip>| {
            c.zip(self.rig.as_ref())
                .and_then(|(c, rig)| rig.clips.rows.get(c))
                .map(|row| row.name.clone())
                .unwrap_or_default()
                .to_variant()
        };
        match what.to_string().as_str() {
            "speed" => m.speed.to_variant(),
            "velocity" => m.velocity.to_variant(),
            "clip" => clip(m.clip),
            "want_clip" => clip(Some(m.want)),
            "want_rate" => m.want_rate.to_variant(),
            "strike_phase" => m.strike_phase.to_variant(),
            "stride_phase" => m.stride_phase.to_variant(),
            "kneel" => m.kneel.to_variant(),
            "shamble" => m.shamble.to_variant(),
            "shambles" => m.shambles.to_variant(),
            "dead_for" => m.dead_for.to_variant(),
            "last_region" => m.last_region.to_variant(),
            "flinch" => m.flinch.to_variant(),
            "shown" => m.shown.to_variant(),
            "cycle_metres" => self
                .rig
                .as_ref()
                .map_or(0.0, |rig| m.cycle_metres(&rig.legs))
                .to_variant(),
            _ => Variant::nil(),
        }
    }
}
