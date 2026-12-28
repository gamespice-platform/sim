//! `GSSimPresentLod`: game-fatal-contact's `FcPlayer.present_lod` judgement for a whole frame of remote bodies.
//!
//! The client hands over every body's position in one `PackedVector3Array` and the camera's frustum, and gets one
//! code per body back (tier, beyond-figure bit, occluder-ray bit; see `gs_sim_present`): one call instead of the
//! per-body vector math and six plane tests in script. Nothing here reads a script object.
//!
//! `schedule` then thins the crowd by those codes and keeps every body's thinning between frames
//! (`FcPlayer.present_lod_coded` for all bodies): the script gets back only the rows to present and the held-gun
//! and figure-range bits that changed.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};

use crate::any_dict;
use godot::prelude::*;
use gs_sim_math::Vec3 as V3;
use gs_sim_present::occlusion::Occlusion;
use gs_sim_present::tags::TagWatch;
use gs_sim_present::{Config, OCCLUSION_CANDIDATE, Plane as P, Scheduler, Thinning, classify};

/// The judgement of one frame, with its buffers kept between frames.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPresentLod {
    planes: Vec<P>,
    flat: Vec<f32>,
    codes: Vec<i32>,
    sched: Scheduler,
    hidden: Vec<i32>,
    ids: Vec<i64>,
    /// Per body of the last `classify_nodes`: whether it stands in the tree.
    inside: Vec<bool>,
    occlusion: Occlusion,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
    tags: TagWatch,
}

fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

#[godot_api]
impl GSSimPresentLod {
    /// One code per body of [param positions] (global, where the script reads `global_position`), judged from
    /// [param eye] looking along [param forward]. [param settings], in this order: near2, cone, radius, farthest2,
    /// far2, anim_far2, anim_near2, figure2 (0: no figure limit), frustum_on (0 or 1), occlusion (0 or 1).
    /// [param frustum] is `Camera3D.get_frustum()`, or empty for the cone. Fewer than ten settings is an error and
    /// returns an empty array.
    #[func]
    fn classify(
        &mut self,
        positions: PackedVector3Array,
        eye: Vector3,
        forward: Vector3,
        frustum: Array<Plane>,
        settings: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.classify");
        self.flat.clear();
        for p in positions.as_slice() {
            self.flat.extend_from_slice(&[p.x, p.y, p.z]);
        }
        self.judge(eye, forward, &frustum, &settings)
    }

    /// [method classify] with the gather done here: each of [param bodies] (`Node3D`s) gives its `global_position`,
    /// and its instance id goes to [method gathered_ids], 0 for a body whose `camera` property is set (the viewer's
    /// own, never thinned), as the script's loop read them. A slot that is not a `Node3D` stands at the origin with id 0.
    #[func]
    fn classify_nodes(
        &mut self,
        bodies: AnyArray,
        eye: Vector3,
        forward: Vector3,
        frustum: Array<Plane>,
        settings: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.classify_nodes");
        self.flat.clear();
        self.ids.clear();
        self.inside.clear();
        let camera = StringName::from("camera");
        for v in bodies.iter_shared() {
            match v.try_to::<Gd<Node3D>>() {
                Ok(body) => {
                    let p = body.get_global_position();
                    self.flat.extend_from_slice(&[p.x, p.y, p.z]);
                    let own = !body.get(&camera).is_nil();
                    self.inside.push(body.is_inside_tree());
                    self.ids
                        .push(if own { 0 } else { body.instance_id().to_i64() });
                }
                Err(_) => {
                    self.flat.extend_from_slice(&[0.0, 0.0, 0.0]);
                    self.ids.push(0);
                    self.inside.push(false);
                }
            }
        }
        self.judge(eye, forward, &frustum, &settings)
    }

    /// The feet the lag pass reads, written in one loop: for each value of [param behaviours] (net behaviours with an
    /// `identity` and a `net_position`) that has an identity that is not predicted ([code]is_predicted()[/code] false),
    /// `feet[identity.net_id] = net_position`. [param feet] is written in place (same keys frame after frame, no rehash);
    /// the script's trimming of keys stays with the caller. Returns how many were written.
    #[func]
    fn write_feet(&mut self, behaviours: AnyDictionary, feet: AnyDictionary) -> i32 {
        crate::calls::hit("GSSimPresentLod.write_feet");
        let identity = StringName::from("identity");
        let net_id = StringName::from("net_id");
        let net_position = StringName::from("net_position");
        let predicted = StringName::from("is_predicted");
        any_dict::edit(feet, |feet| {
            let mut written = 0;
            for (_, v) in any_dict::read(behaviours).iter_shared() {
                let Ok(other) = v.try_to::<Gd<Object>>() else {
                    continue;
                };
                let Ok(mut who) = other.get(&identity).try_to::<Gd<Object>>() else {
                    continue;
                };
                if who.call(&predicted, &[]).booleanize() {
                    continue;
                }
                feet.set(&who.get(&net_id), &other.get(&net_position));
                written += 1;
            }
            written
        })
    }

    /// The bodies [param bodies] whose side look may have changed: the indices where `Vector2i(team, version)` differs
    /// from the body's `_team_judged` (the script's first test in `follow_team_body`; the rest of that test, a dead
    /// body or no mesh, stays in script, which is called for these indices only). A slot that is not a `Node3D` is skipped.
    #[func]
    fn follow_changes(&mut self, bodies: AnyArray, version: i32) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.follow_changes");
        let team = StringName::from("team");
        let judged = StringName::from("_team_judged");
        let mut out: Vec<i32> = Vec::new();
        for (i, v) in bodies.iter_shared().enumerate() {
            let Ok(body) = v.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let want = Vector2i::new(body.get(&team).try_to::<i32>().unwrap_or(0), version);
            let had = body
                .get(&judged)
                .try_to::<Vector2i>()
                .unwrap_or(Vector2i::new(-1, -1));
            if want != had {
                out.push(i as i32);
            }
        }
        PackedInt32Array::from(out.as_slice())
    }

    /// One id per body of the last [method classify_nodes]: its instance id, 0 for the viewer's own.
    #[func]
    pub(crate) fn gathered_ids(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimPresentLod.gathered_ids");
        PackedInt64Array::from(self.ids.as_slice())
    }

    /// The bodies with the instance ids [param ids], and only those, are never hidden by [method hidden_behind] (and so
    /// never thinned for it): team-mates seen through walls. Told when the set changes, not every frame.
    #[func]
    fn set_always_shown(&mut self, ids: PackedInt64Array) {
        crate::calls::hit("GSSimPresentLod.set_always_shown");
        self.occlusion.set_always_shown(ids.as_slice());
    }

    /// Indices of the bodies the last [method classify] marked for the occluder ray.
    #[func]
    fn occlusion_candidates(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.occlusion_candidates");
        self.codes
            .iter()
            .enumerate()
            .filter(|(_, c)| *c & OCCLUSION_CANDIDATE != 0)
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// The bodies of the last [method classify_nodes] the solid world hides, as ascending indices for [method schedule]:
    /// `FcPlayer._behind_world` for each body marked for the occluder ray, with its rays cast in [param space] against
    /// [param mask] from [param eye] and its answer kept here for [param recheck_msec] from [param now_msec]
    /// (`Time.get_ticks_msec()`). With a mask of 0 nothing is hidden.
    #[func]
    pub(crate) fn hidden_behind(
        &mut self,
        space: Gd<PhysicsDirectSpaceState3D>,
        eye: Vector3,
        mask: u32,
        now_msec: i64,
        recheck_msec: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.hidden_behind");
        let mut out = PackedInt32Array::new();
        if self.ids.len() != self.codes.len() {
            return out;
        }
        let mut space = space;
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_from(eye);
        ray.set_collision_mask(mask);
        for (i, code) in self.codes.iter().enumerate() {
            let id = self.ids[i];
            if code & OCCLUSION_CANDIDATE == 0 || id == 0 {
                continue;
            }
            let feet = V3::new(self.flat[i * 3], self.flat[i * 3 + 1], self.flat[i * 3 + 2]);
            let clear = (mask != 0 && self.inside[i]).then_some(|to: V3| {
                ray.set_to(Vector3::new(to.x, to.y, to.z));
                space.intersect_ray(&*ray).is_empty()
            });
            if self
                .occlusion
                .hidden(id, now_msec, recheck_msec, feet, clear)
            {
                out.push(i as i32);
            }
        }
        out
    }

    /// Body [param id]'s name tag shows nothing and cannot until the crosshair nears it: [method wake_tags] says when.
    #[func]
    fn watch_tag(&mut self, id: i64) {
        crate::calls::hit("GSSimPresentLod.watch_tag");
        self.tags.watch(id);
    }

    /// Stops watching every tag (a rule they were judged by changed).
    #[func]
    fn forget_tags(&mut self) {
        crate::calls::hit("GSSimPresentLod.forget_tags");
        self.tags.clear();
    }

    /// Indices of the watched bodies of the last [method classify_nodes] that the look line from [param eye] along
    /// [param forward] may touch, each no longer watched. A body is a ball of [param reach] metres around the point
    /// [param lift] above its feet, no farther than [param range] (0: unlimited).
    #[func]
    fn wake_tags(
        &mut self,
        eye: Vector3,
        forward: Vector3,
        lift: f64,
        reach: f64,
        range: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.wake_tags");
        let mut out = Vec::new();
        self.tags.wake(
            &self.ids,
            &self.flat,
            v3(eye),
            v3(forward),
            lift,
            reach,
            range,
            &mut out,
        );
        PackedInt32Array::from(out.as_slice())
    }

    /// One frame of thinning over the codes of the last [method classify]: [param ids] one per body (instance id,
    /// 0 for a body never thinned), [param hidden] the ascending indices the occluder ray hid, [param delta] the
    /// frame's game time. [param settings], in this order: off_every, off_dt, farthest_dt, far_dt, anim_off_dt,
    /// anim_far_dt, anim_dt, anim_gate (0 or 1). Returns rows of (index, delta, anim gate or NaN) for the bodies
    /// to present; [method held_changes] and [method beyond_changes] then hold the bits that changed.
    #[func]
    pub(crate) fn schedule(
        &mut self,
        ids: PackedInt64Array,
        hidden: PackedInt32Array,
        delta: f64,
        settings: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimPresentLod.schedule");
        let s = settings.as_slice();
        if s.len() < 8 {
            godot_error!("GSSimPresentLod.schedule: {} settings, need 8", s.len());
            return PackedFloat64Array::new();
        }
        let t = Thinning {
            off_every: s[0] as i32,
            off_dt: s[1],
            farthest_dt: s[2],
            far_dt: s[3],
            anim_off_dt: s[4],
            anim_far_dt: s[5],
            anim_dt: s[6],
            anim_gate: s[7] != 0.0,
        };
        self.hidden.clear();
        self.hidden.extend_from_slice(hidden.as_slice());
        self.hidden.sort_unstable();
        self.sched
            .step(&t, ids.as_slice(), &self.codes, &self.hidden, delta);
        PackedFloat64Array::from(self.sched.presents.as_slice())
    }

    /// `index << 1 | thin` for each body whose held gun changed thinning in the last [method schedule].
    #[func]
    pub(crate) fn held_changes(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.held_changes");
        PackedInt32Array::from(self.sched.held.as_slice())
    }

    /// `index << 1 | beyond` for each body whose figure-range bit changed in the last [method schedule].
    #[func]
    pub(crate) fn beyond_changes(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimPresentLod.beyond_changes");
        PackedInt32Array::from(self.sched.beyond.as_slice())
    }

    /// The thinning kept for body [param id]: frames, delta, thin, beyond; empty if it was not in the last crowd.
    #[func]
    fn slot_state(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPresentLod.slot_state");
        match self.sched.slot(id) {
            Some(s) => PackedFloat64Array::from(
                [
                    f64::from(s.frames),
                    s.delta,
                    f64::from(u8::from(s.thin)),
                    f64::from(u8::from(s.beyond)),
                ]
                .as_slice(),
            ),
            None => PackedFloat64Array::new(),
        }
    }

    /// Hands out both bits of body [param id] again on the next [method schedule] (it rebuilt its figure or gun).
    #[func]
    fn refresh(&mut self, id: i64) {
        crate::calls::hit("GSSimPresentLod.refresh");
        self.sched.refresh(id);
    }

    /// Forgets every body's thinning.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimPresentLod.reset");
        self.sched.clear();
    }
}

impl GSSimPresentLod {
    /// The shared half of [method classify] and [method classify_nodes], on positions already in `flat`.
    fn judge(
        &mut self,
        eye: Vector3,
        forward: Vector3,
        frustum: &Array<Plane>,
        settings: &PackedFloat64Array,
    ) -> PackedInt32Array {
        let s = settings.as_slice();
        if s.len() < 10 {
            godot_error!("GSSimPresentLod.classify: {} settings, need 10", s.len());
            return PackedInt32Array::new();
        }
        let cfg = Config {
            near2: s[0],
            cone: s[1],
            radius: s[2],
            farthest2: s[3],
            far2: s[4],
            anim_far2: s[5],
            anim_near2: s[6],
            figure2: s[7],
            frustum_on: s[8] != 0.0,
            occlusion: s[9] != 0.0,
        };
        self.planes.clear();
        self.planes.extend(frustum.iter_shared().map(|p| P {
            normal: V3::new(p.normal.x, p.normal.y, p.normal.z),
            d: p.d,
        }));
        classify(
            &cfg,
            &self.flat,
            v3(eye),
            v3(forward),
            &self.planes,
            &mut self.codes,
        );
        PackedInt32Array::from(self.codes.as_slice())
    }
}
