//! `GSSimKillcamPoses`: the skeleton pose of every drawn player a client's killcam records, in one call over the
//! players' own objects. The pose half of gs-replay's `gs_killcam_host.gd` `_record` with Fatal Contact's
//! `fc_killcam_bodies.gd` `pose_unchanged` and `read_pose` is the specification; a player they would read any other way
//! (another player or figure script, a skeleton whose root bones are not noted yet) is left for them.

use crate::figure_direct;
use crate::killview_roster::names;
use crate::pose;
use crate::roster_tick::field;
use godot::builtin::AnyArray;
use godot::classes::{Engine, Node3D, Skeleton3D};
use godot::prelude::*;
use std::collections::HashSet;

/// Checked objects kept before the set starts over.
const CHECKED_MAX: usize = 4096;

names! {
    script, figure, body_mesh,
    // The figure.
    anim_step, _skeleton, _model, hold, downed, clip, first_person, _st_seen, _st_far,
    // `GSHumanoidPoseRecord._root_bones`' metas on the skeleton.
    pose_roots, pose_roots_n,
}

/// The killcam's pose recorder; [method setup] names the scripts it knows first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcamPoses {
    #[init(val = Names::new())]
    k: Names,
    /// The scripts whose methods are done here: player and figure.
    scripts: Option<[InstanceId; 2]>,
    gun: i64,
    third: i64,
    death: StringName,
    support_range: f64,
    /// Objects whose script was found to be a known one.
    pub(crate) checked: HashSet<InstanceId>,
}

enum Taken {
    Kept(Variant),
    Read(PackedFloat32Array),
}

#[godot_api]
impl GSSimKillcamPoses {
    /// The call's layout level.
    #[constant]
    const API: i64 = 1;

    /// Players of exactly [param player] whose figure is exactly [param figure] are read here; any other (a subclass may
    /// override what is done here) is left. [param gun] is the figure's `Hold.GUN`, [param third] its third person view,
    /// [param death] its death clip and [param support_range] how far the support hand is held to the gun.
    #[func]
    fn setup(
        &mut self,
        player: Gd<Object>,
        figure: Gd<Object>,
        gun: i64,
        third: i64,
        death: StringName,
        support_range: f64,
    ) {
        crate::calls::hit("GSSimKillcamPoses.setup");
        self.scripts = Some([player, figure].map(|s| s.instance_id()));
        self.gun = gun;
        self.third = third;
        self.death = death;
        self.support_range = support_range;
        self.checked.clear();
    }

    /// Puts the pose of each of [param players] into [param held] under his id in [param ids]: the one in [param last]
    /// while [param keep] is on and his figure's animation step has not run out since the process frame [param read_at]
    /// has for him, else his skeleton's, noting the frame there. Nothing is held for a body nobody sees. Returns how many
    /// were kept, then the places left for the script.
    #[func]
    pub(crate) fn record(
        &mut self,
        players: AnyArray,
        ids: VarArray,
        last: VarDictionary,
        mut held: VarDictionary,
        mut read_at: VarDictionary,
        keep: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimKillcamPoses.record");
        self.trim();
        let now = Engine::singleton().get_process_frames() as i64;
        let mut kept = 0;
        let mut out = PackedInt32Array::new();
        out.push(0);
        for (i, player) in players.iter_shared().enumerate() {
            let taken = player.try_to::<Gd<Object>>().ok().and_then(|p| {
                let id = ids.get(i)?;
                let key = p.instance_id().to_i64();
                let was = if keep { last.get(&id) } else { None };
                let was = was.zip(read_at.get(key).and_then(|at| at.try_to::<i64>().ok()));
                Some((id, key, self.pose(&p, was, now)?))
            });
            match taken {
                Some((id, _, Taken::Kept(row))) => {
                    held.set(&id, &row);
                    kept += 1;
                }
                Some((id, key, Taken::Read(row))) => {
                    read_at.set(key, now);
                    if !row.is_empty() {
                        held.set(&id, &row.to_variant());
                    }
                }
                None => out.push(i as i32),
            }
        }
        out[0] = kept;
        out
    }
}

impl GSSimKillcamPoses {
    /// Before a call: an install that ran for hours starts its checked set over.
    pub(crate) fn trim(&mut self) {
        if self.checked.len() > CHECKED_MAX {
            self.checked.clear();
        }
    }

    pub(crate) fn known(&mut self, obj: &Gd<Object>, which: usize) -> bool {
        let id = obj.instance_id();
        if self.checked.contains(&id) {
            return true;
        }
        let script = obj.get(&self.k.script).object_id();
        let known = script.is_some() && script == self.scripts.map(|s| s[which]);
        if known {
            self.checked.insert(id);
        }
        known
    }

    /// `pose_unchanged`, then `pose_of`; `was` is the pose held last and the frame it was read on.
    fn pose(&mut self, p: &Gd<Object>, was: Option<(Variant, i64)>, now: i64) -> Option<Taken> {
        if !self.known(p, 0) {
            return None;
        }
        let nothing = Some(Taken::Read(PackedFloat32Array::new()));
        let body = p.get(&self.k.body_mesh);
        let figure = p.get(&self.k.figure);
        if body.is_nil() || figure.is_nil() {
            return nothing;
        }
        if !body.try_to::<Gd<Node3D>>().ok()?.is_visible() {
            return nothing;
        }
        let figure = figure.try_to::<Gd<Object>>().ok()?;
        if !self.known(&figure, 1) {
            return None;
        }
        if let Some((row, at)) = was
            && at >= 0
            && now - at
                < match figure_direct::step(&figure) {
                    Some(step) => step,
                    None => field::<i64>(&figure, &self.k.anim_step)?,
                }
        {
            return Some(Taken::Kept(row));
        }
        self.read(&figure).map(Taken::Read)
    }

    /// `GSHumanoidFigure.pose_record`.
    pub(crate) fn read(&self, figure: &Gd<Object>) -> Option<PackedFloat32Array> {
        let k = &self.k;
        let skeleton = field::<Gd<Skeleton3D>>(figure, &k._skeleton)?;
        let model = field::<Gd<Node3D>>(figure, &k._model)?;
        if !skeleton.has_meta(&k.pose_roots) || !skeleton.has_meta(&k.pose_roots_n) {
            return None;
        }
        let count = skeleton.get_meta(&k.pose_roots_n).try_to::<i64>().ok()?;
        if count != i64::from(skeleton.get_bone_count()) {
            return None;
        }
        let roots = skeleton.get_meta(&k.pose_roots).try_to().ok()?;
        let unheld = self.unheld(figure)?;
        let mut row = pose::read(&skeleton, &model, &roots);
        if unheld && !row.is_empty() {
            row[0] = -row[0];
        }
        Some(row)
    }

    /// `_mark_unheld`: whether the row says the support hand was not held to the gun.
    fn unheld(&self, figure: &Gd<Object>) -> Option<bool> {
        let k = &self.k;
        if field::<i64>(figure, &k.hold)? != self.gun
            || field::<bool>(figure, &k.downed)?
            || field::<StringName>(figure, &k.clip)? == self.death
        {
            return Some(false);
        }
        Some(
            field::<i64>(figure, &k.first_person)? != self.third
                || !field::<bool>(figure, &k._st_seen)?
                || field::<f64>(figure, &k._st_far)? > self.support_range,
        )
    }
}
