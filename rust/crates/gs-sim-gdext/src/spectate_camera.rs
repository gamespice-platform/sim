//! `GSSimSpectateCamera`: where a spectator's camera is, whole. GameSpice Spectate's `GSSpectatorManager.camera_of` is one
//! call to it. The game's `pose_fn` and `body_fn` are asked from here, with nothing of this object borrowed; which way a
//! death camera stands is `gs_sim_present::stand_back`, the pull out of the level `gs_sim_present::camera_arm`.

pub(crate) mod host;
use godot::builtin::VarDictionary;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, Time, World3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::camera_arm::{Arm, Tuning};
use gs_sim_present::stand_back::{Reach, StandBack, flat};
use std::collections::HashMap;

use crate::camera_sweep::Sweep;
use crate::names::{held, names, read};
use crate::spectate_history::GSSimSpectateHistory;

names!(Keys {
    views = "_views",
    rules,
    fixed_cameras,
    pose_fn,
    body_fn,
    camera_world,
    camera_mask,
    history,
    ring = "_ring",
    tick = "_tick",
    mode,
    target,
    killer,
    free_position,
    free_basis,
    fixed_index,
    death_position,
    delay_ticks,
    death_cam_on_body,
    chase_distance,
    chase_height,
});

/// `GSSpectatorView.Mode`.
const DEATH_CAM: i64 = 1;
const FREEZE_CAM: i64 = 2;
const FIXED: i64 = 3;
const FIRST_PERSON: i64 = 4;
const CHASE: i64 = 5;
const ROAMING: i64 = 6;

/// A `GSCameraProbe`'s stock radius and skin, and its times.
const RADIUS: f64 = 0.23;
const TUNING: Tuning = Tuning {
    look_ahead: 0.2,
    pull_in: 0.1,
    ease_out: 0.3,
    cut_distance: 4.0,
    still_recheck: 0.1,
};
/// Microseconds without a frame after which the camera starts where the sweep says.
const SILENCE: u64 = 1_000_000;

/// Metres above a body of the point the death camera is pulled toward.
const PIVOT_HEIGHT: f32 = 1.0;
/// Metres above where they fell of a death camera that does not stand back.
const LOOK_HEIGHT: f32 = 2.0;
/// How far back from the body, and how high, one that does stands.
const REACH: Reach = Reach {
    distance: 2.5,
    height: 1.8,
};
/// Metres across the floor within which a killer stands over the body: the death camera stands back then too, or its eye
/// is above their head looking at their feet.
const NEAR: f32 = 2.0;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

/// A camera at `from` looking at `at`; level when the two are one point.
fn looking_from(from: Vector3, at: Vector3) -> Transform3D {
    let dir = at - from;
    if dir.length_squared() < 0.0001 {
        return Transform3D::new(Basis::IDENTITY, from);
    }
    // Looking straight up or down has no "up" to keep: the basis would be degenerate and the world would vanish.
    let up = if dir.normalized().dot(Vector3::UP).abs() > 0.999 {
        Vector3::FORWARD
    } else {
        Vector3::UP
    };
    Transform3D::new(Basis::looking_at_ex(dir).up(up).done(), from)
}

/// The level the camera stays out of.
struct Level<'a> {
    space: Gd<PhysicsDirectSpaceState3D>,
    sweep: &'a mut Sweep,
    mask: u32,
}

impl Level<'_> {
    fn clear(&mut self, from: Vec3, to: Vec3) -> f64 {
        self.sweep.clear_length(&mut self.space, g(from), g(to))
    }

    /// Whether anything stands between the eye wanted at `look`, pulled toward `pivot`, and `killer`.
    fn hides(&mut self, pivot: Vector3, look: Vector3, killer: Vector3) -> bool {
        let reach = self.clear(v(pivot), v(look));
        let from = pivot + (look - pivot).normalized_or_zero() * reach as f32;
        if from.distance_squared_to(killer) <= 0.01 {
            return false;
        }
        let Some(mut ray) = PhysicsRayQueryParameters3D::create(from, killer) else {
            return false;
        };
        ray.set_collision_mask(self.mask);
        !self.space.intersect_ray(&ray).is_empty()
    }
}

/// What is kept of one viewer between frames.
#[derive(Default)]
struct Viewer {
    arm: Arm,
    /// When the arm last answered, microseconds; 0 never.
    last: u64,
    stand: StandBack,
}

impl Viewer {
    /// `wanted` pulled toward `pivot` until it is clear of the level.
    fn clear_of(&mut self, level: &mut Option<Level>, pivot: Vector3, wanted: Vector3) -> Vector3 {
        let Some(level) = level else {
            return wanted;
        };
        let now = Time::singleton().get_ticks_usec();
        let since = now.saturating_sub(self.last);
        let mut delta = 0.0;
        if self.last == 0 || since > SILENCE {
            self.arm.reset();
        } else {
            delta = since as f64 / 1_000_000.0;
        }
        self.last = now;
        g(self
            .arm
            .resolve(v(pivot), v(wanted), delta, &TUNING, &mut |a, b| {
                level.clear(a, b)
            }))
    }
}

/// A death: where they fell, who did it and where that one is, when anything says.
struct Death {
    at: Vector3,
    killed: bool,
    killer: Option<Vector3>,
}

impl Death {
    /// Fixed on where they fell, looking at whoever did it.
    fn view(&self, viewer: &mut Viewer, level: &mut Option<Level>) -> Transform3D {
        let up = Vector3::UP;
        let look = self.at + up * LOOK_HEIGHT;
        let pivot = self.at + up * PIVOT_HEIGHT;
        let killer = self.killer.unwrap_or(self.at);
        let across = Vector2::new(killer.x - self.at.x, killer.z - self.at.z);
        let near = self.killer.is_some() && across.length_squared() < NEAR * NEAR;
        if !self.killed || !self.stands_back(viewer, level, pivot, look, killer, near) {
            let eye = viewer.clear_of(level, pivot, look);
            return looking_from(eye, killer);
        }
        // A killer behind a wall is a frame of the wall, so the camera stands back on the open side and looks at the body.
        let mut away = flat(v(self.at - killer));
        if let Some(level) = level {
            away = viewer
                .stand
                .side(v(self.at), v(pivot), away, REACH, &mut |a, b| {
                    level.clear(a, b)
                });
        }
        let wanted = self.at + g(away) * REACH.distance as f32 + up * REACH.height as f32;
        let eye = viewer.clear_of(level, pivot, wanted);
        looking_from(eye, self.at + up * 0.5)
    }

    /// Decided once a death, so a killer stepping in and out of reach does not cut the camera. Without a level nothing is
    /// kept: one set later is asked.
    fn stands_back(
        &self,
        viewer: &mut Viewer,
        level: &mut Option<Level>,
        pivot: Vector3,
        look: Vector3,
        killer: Vector3,
        near: bool,
    ) -> bool {
        let Some(level) = level else {
            return near;
        };
        viewer
            .stand
            .hidden(v(self.at), || near || level.hides(pivot, look, killer))
    }

    /// On the body, wherever it has fallen to, from `away` of it.
    fn body_view(
        &self,
        viewer: &mut Viewer,
        level: &mut Option<Level>,
        body: Vector3,
        away: Vec3,
    ) -> Transform3D {
        let up = Vector3::UP;
        let mut pivot = body + up * PIVOT_HEIGHT;
        let mut offset = g(away) * REACH.distance as f32 + up * REACH.height as f32;
        if let Some(level) = level {
            // The eye is pulled toward the pivot, so the pivot itself has to be on the body's side of a ceiling.
            pivot = body + up * level.clear(v(body), v(pivot)) as f32;
            offset =
                g(viewer
                    .stand
                    .offset(v(self.at), v(body), v(pivot), away, REACH, &mut |a, b| {
                        level.clear(a, b)
                    }));
        }
        let eye = viewer.clear_of(level, pivot, body + offset);
        looking_from(eye, body)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpectateCamera {
    keys: Keys,
    viewers: HashMap<GString, Viewer>,
    sweep: Option<Sweep>,
}

#[godot_api]
impl GSSimSpectateCamera {
    #[constant]
    const API: i64 = 1;

    /// Where the camera of [param key], a viewer of [param manager] (a `GSSpectatorManager`), is now; identity for one that
    /// watches nothing or whose target has no pose.
    #[func(gd_self)]
    pub(crate) fn camera(this: Gd<Self>, manager: Gd<Object>, key: GString) -> Transform3D {
        crate::calls::hit("GSSimSpectateCamera.camera");
        Self::shot(this, &manager, &key).unwrap_or(Transform3D::IDENTITY)
    }

    /// The next camera of [param key] starts where it belongs instead of easing there: a death is a cut.
    #[func]
    fn reset(&mut self, key: GString) {
        crate::calls::hit("GSSimSpectateCamera.reset");
        if let Some(viewer) = self.viewers.get_mut(&key) {
            viewer.arm.reset();
        }
    }

    /// Drops all that is kept of [param key].
    #[func]
    fn forget(&mut self, key: GString) {
        crate::calls::hit("GSSimSpectateCamera.forget");
        self.viewers.remove(&key);
    }

    /// How many viewers have a camera of their own here.
    #[func]
    fn viewers(&self) -> i64 {
        crate::calls::hit("GSSimSpectateCamera.viewers");
        self.viewers.len() as i64
    }
}

/// Where a manager's poses come from.
struct Poses {
    hook: Callable,
    /// The recorded past, its tick and how far back to look, when spectators are delayed.
    past: Option<(Option<Gd<GSSimSpectateHistory>>, i64, i64)>,
}

impl Poses {
    fn of(&self, key: &GString) -> Option<Transform3D> {
        if key.is_empty() {
            return None;
        }
        if let Some((ring, tick, delay)) = &self.past {
            return ring.as_ref()?.bind().at(*tick, *delay, key);
        }
        if !self.hook.is_valid() {
            return None;
        }
        #[cfg(all(
            feature = "zombie",
            feature = "survivors",
            feature = "motor",
            feature = "players",
            feature = "killview",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        if let Some(host) = self.hook.object() {
            static ZZ: crate::stock::Stock =
                crate::stock::Stock::new("zz_spectate.gd", &["_pose_of"]);
            if ZZ.extends(&host) && ZZ.own(&host) == 0 {
                return Some(host::zz_pose(&host, key));
            }
        }
        #[cfg(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank"
        ))]
        if let Some(host) = self.hook.object() {
            static BFH: crate::stock::Stock = crate::stock::Stock::new(
                "bfh_spectate.gd",
                &["_pose_of", "pose_of", "_players", "eye_pose"],
            );
            if BFH.extends(&host) && BFH.own(&host) == 0 {
                return Some(crate::buses_port::world::pose(&host, key));
            }
        }
        self.hook.call(&[key.to_variant()]).try_to().ok()
    }
}

fn hook(of: &Gd<Object>, name: &StringName) -> Callable {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

impl GSSimSpectateCamera {
    fn shot(mut this: Gd<Self>, manager: &Gd<Object>, key: &GString) -> Option<Transform3D> {
        let me = this.bind();
        let k = &me.keys;
        let view = read::<VarDictionary>(manager, &k.views)
            .get(key)?
            .try_to::<Gd<Object>>()
            .ok()?;
        let mode = read::<i64>(&view, &k.mode);
        match mode {
            ROAMING => {
                return Some(Transform3D::new(
                    view.get(&k.free_basis).try_to().ok()?,
                    read(&view, &k.free_position),
                ));
            }
            FIXED => {
                let cameras = read::<Array<Transform3D>>(manager, &k.fixed_cameras);
                let count = cameras.len() as i64;
                if count == 0 {
                    return None;
                }
                return cameras.get(read::<i64>(&view, &k.fixed_index).rem_euclid(count) as usize);
            }
            DEATH_CAM | FREEZE_CAM | FIRST_PERSON | CHASE => {}
            _ => return None,
        }
        let rules = held::<Object>(manager, &k.rules)?;
        let delay = read::<i64>(&rules, &k.delay_ticks);
        let poses = Poses {
            hook: hook(manager, &k.pose_fn),
            past: (delay > 0).then(|| {
                let ring = held::<Object>(manager, &k.history).and_then(|h| held(&h, &k.ring));
                (ring, read(manager, &k.tick), delay)
            }),
        };
        let space = held::<World3D>(manager, &k.camera_world)
            .and_then(|world| world.get_direct_space_state());
        let mask = read::<i64>(manager, &k.camera_mask) as u32;

        if mode != DEATH_CAM {
            let target: GString = read(&view, &k.target);
            let chase = (mode == CHASE).then(|| {
                (
                    read::<f64>(&rules, &k.chase_distance) as f32,
                    read::<f64>(&rules, &k.chase_height) as f32,
                )
            });
            drop(me);
            let pose = poses.of(&target)?;
            let Some((back, high)) = chase else {
                return Some(pose);
            };
            let wanted =
                pose.origin + pose.basis.col_c().normalized_or_zero() * back + Vector3::UP * high;
            let eye = this.bind_mut().with(key, space, mask, |viewer, level| {
                viewer.clear_of(level, pose.origin, wanted)
            });
            return Some(Transform3D::new(pose.basis, eye));
        }

        let killer: GString = read(&view, &k.killer);
        let at: Vector3 = read(&view, &k.death_position);
        let on_body = read::<bool>(&rules, &k.death_cam_on_body);
        let body_fn = hook(manager, &k.body_fn);
        drop(me);
        // Everything the game answers is asked first, with nothing of this object borrowed.
        if !on_body {
            let death = Death {
                at,
                killed: !killer.is_empty(),
                killer: poses.of(&killer).map(|p| p.origin),
            };
            return Some(
                this.bind_mut()
                    .with(key, space, mask, |viewer, level| death.view(viewer, level)),
            );
        }
        let body = Some(&body_fn)
            .filter(|hook| hook.is_valid())
            .and_then(|hook| hook.call(&[key.to_variant()]).try_to::<Vector3>().ok())
            .filter(|body| body.is_finite())
            .unwrap_or(at + Vector3::UP * 0.5);
        let found = if killer == *key {
            None
        } else {
            poses.of(&killer).map(|p| p.origin)
        };
        // Away from the killer; with none (a fall, a suicide), behind where the body faced.
        let mut away = found.map_or(Vector3::ZERO, |killer| at - killer);
        away.y = 0.0;
        if away.length_squared() <= 0.0001 {
            away = poses.of(key).map_or(Vector3::BACK, |p| p.basis.col_c());
        }
        let away = flat(v(away));
        let death = Death {
            at,
            killed: true,
            killer: found,
        };
        Some(this.bind_mut().with(key, space, mask, |viewer, level| {
            death.body_view(viewer, level, body, away)
        }))
    }

    /// `step` with what is kept of `key` and the level, which is none without a `space`.
    fn with<T>(
        &mut self,
        key: &GString,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
        step: impl FnOnce(&mut Viewer, &mut Option<Level>) -> T,
    ) -> T {
        let viewer = self.viewers.entry(key.clone()).or_default();
        let sweep = &mut self.sweep;
        let mut level = space.map(|space| {
            let sweep = sweep.get_or_insert_with(Sweep::new);
            sweep.aim(RADIUS, mask);
            Level { space, sweep, mask }
        });
        step(viewer, &mut level)
    }
}
