//! [`ZeePose`] over the pack's `ZeeWeaponPose` script object, whose settings and postures it reads itself.

use godot::builtin::VarArray;
use godot::prelude::*;
use gs_sim_hold::Key;
use gs_sim_hold::zee_pose::{Moved, Moves, Posture, Tuning, ZeePose};

use crate::names::{held, names, read};
use crate::world_hold::{gt, v3};

names!(PoseNames {
    tunables,
    rules,
    gun_strafe,
    weight,
    feel,
    fire_interval,
    aim_kick_steadiness,
    aim_sway_scale,
    idle_breath,
    aim_shift,
    pivot,
    deploy = "_deploy",
    reload = "_reload",
    release_at = "_release_at",
    release = "_release",
    charge = "_charge",
    aim = "_aim",
    sprint = "_sprint",
});

names!(RuleNames {
    sway,
    bob,
    landing,
    kick,
    aim_steadiness,
    strafe_tilt,
    strafe_yaw,
    strafe_aimed,
    strafe_response,
    tilt,
    yaw,
    aimed,
    response,
});

names!(TuningNames {
    sway_amount,
    sway_reference,
    sway_response,
    sway_roll,
    strafe_reference,
    strafe_response,
    strafe_roll,
    strafe_yaw,
    strafe_slide,
    bob_amount,
    bob_lateral,
    bob_reference,
    bob_per_metre,
    bob_max_rate,
    bob_response,
    kick_pitch,
    kick_knee,
    kick_yaw,
    kick_roll,
    kick_back,
    kick_back_max,
    kick_min,
    kick_min_back,
    kick_response,
    kick_rate_ref,
    kick_rate_max,
    camera_share,
    sprint_offset,
    sprint_rotation,
    sprint_bob,
    sprint_bob_roll,
    charge_pull,
    landing_dip,
    landing_response,
    inspect_seconds,
    inspect_cancel_seconds,
    inspect_keys,
    draw_keys,
    reload_keys,
});

/// The script's rows of `[time, position, degrees]`; none when a row is not one.
fn keys_of(rows: &VarArray) -> Vec<Key> {
    let row = |row: Variant| -> Option<Key> {
        let row = row.try_to::<VarArray>().ok()?;
        let t = row.get(0)?;
        Some(Key {
            t: t.try_to::<f64>()
                .or_else(|_| t.try_to::<i64>().map(|t| t as f64))
                .ok()?,
            pos: v3(row.get(1)?.try_to().ok()?),
            rot: v3(row.get(2)?.try_to().ok()?),
        })
    };
    rows.iter_shared()
        .map(row)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// How one player's first-person Zee gun moves: sway, bob, kick, landing, inspect and the
/// authored moves. `pose` is always the script object that holds the settings.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeePose {
    pose: ZeePose,
    action_keys: Vec<Key>,
    names: PoseNames,
    rules: RuleNames,
    tuning: TuningNames,
}

impl GSSimZeePose {
    fn tunables(&self, of: &Gd<RefCounted>) -> Option<Gd<RefCounted>> {
        held(of, &self.names.tunables)
    }

    fn tuning(&self, of: &Gd<RefCounted>) -> Tuning {
        let n = &self.tuning;
        let f = |name: &StringName| read::<f64>(of, name);
        Tuning {
            sway_amount: f(&n.sway_amount),
            sway_reference: f(&n.sway_reference),
            sway_response: f(&n.sway_response),
            sway_roll: f(&n.sway_roll),
            strafe_reference: f(&n.strafe_reference),
            strafe_response: f(&n.strafe_response),
            strafe_roll: f(&n.strafe_roll),
            strafe_yaw: f(&n.strafe_yaw),
            strafe_slide: f(&n.strafe_slide),
            bob_amount: f(&n.bob_amount),
            bob_lateral: f(&n.bob_lateral),
            bob_reference: f(&n.bob_reference),
            bob_per_metre: f(&n.bob_per_metre),
            bob_max_rate: f(&n.bob_max_rate),
            bob_response: f(&n.bob_response),
            kick_pitch: f(&n.kick_pitch),
            kick_knee: f(&n.kick_knee),
            kick_yaw: f(&n.kick_yaw),
            kick_roll: f(&n.kick_roll),
            kick_back: f(&n.kick_back),
            kick_back_max: f(&n.kick_back_max),
            kick_min: f(&n.kick_min),
            kick_min_back: f(&n.kick_min_back),
            kick_response: f(&n.kick_response),
            kick_rate_ref: f(&n.kick_rate_ref),
            kick_rate_max: f(&n.kick_rate_max),
            sprint_offset: v3(read(of, &n.sprint_offset)),
            sprint_rotation: v3(read(of, &n.sprint_rotation)),
            sprint_bob: f(&n.sprint_bob),
            sprint_bob_roll: f(&n.sprint_bob_roll),
            charge_pull: f(&n.charge_pull),
            landing_dip: f(&n.landing_dip),
            landing_response: f(&n.landing_response),
            inspect_seconds: f(&n.inspect_seconds),
            inspect_cancel_seconds: f(&n.inspect_cancel_seconds),
        }
    }

    fn posture(&self, of: &Gd<RefCounted>) -> Posture {
        let n = &self.names;
        let f = |name: &StringName| read::<f64>(of, name);
        let mut posture = Posture {
            deploy: f(&n.deploy),
            reload: f(&n.reload),
            release_at: f(&n.release_at),
            release: f(&n.release),
            charge: f(&n.charge),
            aim: f(&n.aim),
            sprint: f(&n.sprint),
            weight: f(&n.weight),
            feel: f(&n.feel),
            fire_interval: f(&n.fire_interval),
            aim_kick_steadiness: f(&n.aim_kick_steadiness),
            aim_sway_scale: f(&n.aim_sway_scale),
            idle_breath: f(&n.idle_breath),
            aim_shift: v3(read(of, &n.aim_shift)),
            pivot: v3(read(of, &n.pivot)),
            ..Posture::default()
        };
        let Some(rules) = held::<RefCounted>(of, &n.rules) else {
            return posture;
        };
        let n = &self.rules;
        let gun = read::<VarDictionary>(of, &self.names.gun_strafe);
        // The gun's own strafe number when it has one, else the rule's.
        let strafe = |key: &StringName, rule: &StringName| {
            gun.get(key)
                .and_then(|own| {
                    own.try_to::<f64>()
                        .or_else(|_| own.try_to::<i64>().map(|own| own as f64))
                        .ok()
                })
                .unwrap_or_else(|| read(&rules, rule))
        };
        posture.sway = read(&rules, &n.sway);
        posture.bob = read(&rules, &n.bob);
        posture.landing = read(&rules, &n.landing);
        posture.kick = read(&rules, &n.kick);
        posture.aim_steadiness = read(&rules, &n.aim_steadiness);
        posture.strafe_tilt = strafe(&n.tilt, &n.strafe_tilt);
        posture.strafe_yaw = strafe(&n.yaw, &n.strafe_yaw);
        posture.strafe_aimed = strafe(&n.aimed, &n.strafe_aimed);
        posture.strafe_response = strafe(&n.response, &n.strafe_response);
        posture
    }
}

#[godot_api]
impl GSSimZeePose {
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn advance(
        &mut self,
        pose: Gd<RefCounted>,
        delta: f64,
        look: Vector2,
        speed: f64,
        on_floor: bool,
        crouched: bool,
        strafe: f64,
    ) {
        crate::calls::hit("GSSimZeePose.advance");
        let Some(tunables) = self.tunables(&pose) else {
            return;
        };
        let moved = Moved {
            look_x: f64::from(look.x),
            look_y: f64::from(look.y),
            speed,
            on_floor,
            crouched,
            strafe,
        };
        let (tuning, posture) = (self.tuning(&tunables), self.posture(&pose));
        self.pose.advance(delta, &moved, &tuning, &posture);
    }

    /// Where the gun sits off its rest place this frame.
    #[func]
    pub(super) fn offset(&self, pose: Gd<RefCounted>) -> Transform3D {
        crate::calls::hit("GSSimZeePose.offset");
        let Some(tunables) = self.tunables(&pose) else {
            return Transform3D::IDENTITY;
        };
        let posture = self.posture(&pose);
        let keys = |plays: bool, name: &StringName| {
            if plays {
                keys_of(&read(&tunables, name))
            } else {
                Vec::new()
            }
        };
        let draw = keys(posture.deploy < 1.0, &self.tuning.draw_keys);
        let reload = keys(
            posture.reload > 0.0 || posture.release > 0.0,
            &self.tuning.reload_keys,
        );
        let inspect = keys(self.pose.inspect < 1.0, &self.tuning.inspect_keys);
        let moves = Moves {
            draw: &draw,
            reload: &reload,
            action: &self.action_keys,
            inspect: &inspect,
        };
        gt(self.pose.offset(&self.tuning(&tunables), &posture, &moves))
    }

    /// A shot's kick; `side` below zero turns it the other way.
    #[func]
    pub(crate) fn punch(&mut self, pose: Gd<RefCounted>, recoil: Vector2, side: f64) {
        crate::calls::hit("GSSimZeePose.punch");
        let Some(tunables) = self.tunables(&pose) else {
            return;
        };
        let (tuning, posture) = (self.tuning(&tunables), self.posture(&pose));
        self.pose.punch(
            f64::from(recoil.x),
            f64::from(recoil.y),
            if side < 0.0 { -1.0 } else { 1.0 },
            &tuning,
            &posture,
        );
    }

    /// The part of the kick the camera shares, in degrees.
    #[func]
    pub(crate) fn view_punch(&self, pose: Gd<RefCounted>) -> Vector2 {
        crate::calls::hit("GSSimZeePose.view_punch");
        let share: f64 = self
            .tunables(&pose)
            .map(|tunables| read(&tunables, &self.tuning.camera_share))
            .unwrap_or_default();
        let [x, y, _] = self.pose.turned;
        Vector2::new(x as f32, y as f32) * share as f32
    }

    #[func]
    fn land(&mut self, pose: Gd<RefCounted>, impact: f64) {
        crate::calls::hit("GSSimZeePose.land");
        if let Some(tunables) = self.tunables(&pose) {
            self.pose.land(impact, &self.tuning(&tunables));
        }
    }

    /// A swing or a throw begins; fewer than two keys is no move.
    #[func]
    pub(crate) fn act(&mut self, keys: VarArray, seconds: f64) {
        crate::calls::hit("GSSimZeePose.act");
        let keys = keys_of(&keys);
        if keys.len() >= 2 {
            self.action_keys = keys;
            self.pose.act(seconds);
        }
    }

    #[func]
    fn action_fraction(&self) -> f64 {
        crate::calls::hit("GSSimZeePose.action_fraction");
        self.pose.action
    }

    #[func]
    fn start_inspect(&mut self, pose: Gd<RefCounted>) -> bool {
        crate::calls::hit("GSSimZeePose.start_inspect");
        let posture = self.posture(&pose);
        self.pose.start_inspect(&posture)
    }

    #[func]
    pub(crate) fn cancel_inspect(&mut self) {
        crate::calls::hit("GSSimZeePose.cancel_inspect");
        self.pose.cancel_inspect();
    }

    #[func]
    fn inspecting(&self) -> bool {
        crate::calls::hit("GSSimZeePose.inspecting");
        self.pose.inspecting()
    }

    #[func]
    fn inspect_fraction(&self) -> f64 {
        crate::calls::hit("GSSimZeePose.inspect_fraction");
        self.pose.inspect
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimZeePose.reset");
        self.pose.reset();
    }

    /// The motion's numbers, as `ZeeWeaponPose.describe()` names them.
    #[func]
    fn describe(&self) -> VarDictionary {
        crate::calls::hit("GSSimZeePose.describe");
        let p = &self.pose;
        let [x, y, z] = p.turned;
        vdict! {
            "sway" => Vector2::new(p.sway_x as f32, p.sway_y as f32),
            "roll" => p.roll,
            "strafe" => p.strafe,
            "bob" => p.bob,
            "kick" => p.kick,
            "kick_rotation" => Vector3::new(x as f32, y as f32, z as f32),
            "landing" => p.landing,
            "action" => p.action,
            "inspect" => p.inspect,
        }
    }
}
