//! `GSSimRemoteRender`'s crowd rows: a remote body the script presented with nothing left to change is presented here
//! from the next frame on (`crowd_step`), its turn, held gate and anim gate read from the state it is drawn from, until
//! something it stands on changes and the script takes it back (`crowd_drop`, or a check here that fails). The script
//! is then only told which bodies have work (`crowd_work`). The rows' numbers are `gs_sim_present::rows`.

use std::collections::HashMap;

use crate::remote_render::{GSSimRemoteRender, basis_of, read_rules, rows_of};
use godot::classes::MeshInstance3D;
use godot::prelude::*;
use gs_sim_present::pose::{basis_equal_approx, pose_basis};
use gs_sim_present::rows::{
    CLIP_NUMS, ClipRow, DrawnRow, Motion, ROW_NUMS, RowNums, WORK_STEPS, WORK_TAG, WORK_TELL,
};

/// Values of [method GSSimRemoteRender.crowd_arm]'s refs.
const ROW_REFS: usize = 7;

pub(crate) struct Row {
    controller: Gd<Object>,
    health: Gd<Object>,
    mesh: Gd<Node3D>,
    skin: Option<Gd<MeshInstance3D>>,
    held: Gd<Node3D>,
    fore: Option<InstanceId>,
    nums: RowNums,
    pub(crate) clip: Option<Clip>,
}

/// The clip input of a body whose steps are taken here too ([method GSSimRemoteRender.crowd_clip_arm]): its figure's
/// motion dictionary, and what was last written into it.
pub(crate) struct Clip {
    pub(crate) row: ClipRow,
    motion: VarDictionary,
    last: Option<Motion>,
}

impl Clip {
    /// Writes what [param now] changed into the figure's dictionary.
    pub(crate) fn write(&mut self, now: Motion) {
        let was = self.last.replace(now);
        let mut set = |key: &str, same: fn(&Motion, &Motion) -> bool, value: Variant| {
            if was.is_none_or(|w| !same(&w, &now)) {
                self.motion.set(key, &value);
            }
        };
        set(
            "on_floor",
            |a, b| a.on_floor == b.on_floor,
            now.on_floor.to_variant(),
        );
        set(
            "vertical",
            |a, b| a.vertical == b.vertical,
            now.vertical.to_variant(),
        );
        set(
            "crouched",
            |a, b| a.crouched == b.crouched,
            now.crouched.to_variant(),
        );
        set(
            "crouch",
            |a, b| a.crouch == b.crouch,
            now.crouch.to_variant(),
        );
        set(
            "sliding",
            |a, b| a.sliding == b.sliding,
            now.sliding.to_variant(),
        );
        set(
            "swimming",
            |a, b| a.swimming == b.swimming,
            now.swimming.to_variant(),
        );
        set(
            "climbing",
            |a, b| a.climbing == b.climbing,
            now.climbing.to_variant(),
        );
        set(
            "velocity",
            |a, b| a.velocity == b.velocity,
            Vector3::from_array(now.velocity).to_variant(),
        );
        set("aim", |a, b| a.aim == b.aim, now.aim.to_variant());
        set(
            "sprinting",
            |a, b| a.sprinting == b.sprinting,
            now.sprinting.to_variant(),
        );
    }
}

/// A body presented here this frame: its index in the crowd, id and delta, then its work.
pub(crate) struct Stepped {
    pub(crate) at: usize,
    pub(crate) id: i64,
    pub(crate) delta: f64,
    pub(crate) flags: i64,
    pub(crate) step: f64,
    pub(crate) drawn: DrawnRow,
}

/// Every armed row and the frame being presented.
#[derive(Default)]
pub(crate) struct CrowdRows {
    pub(crate) rows: HashMap<i64, Row>,
    pub(crate) stepped: Vec<Stepped>,
    ids: Vec<i64>,
    names: Option<Names>,
}

/// Property names read of every body every frame.
struct Names {
    state: StringName,
    block: StringName,
    pitch: StringName,
    alive: StringName,
}

impl Names {
    fn new() -> Self {
        Self {
            state: StringName::from("state"),
            block: StringName::from("_f"),
            pitch: StringName::from("pitch"),
            alive: StringName::from("alive"),
        }
    }
}

impl CrowdRows {
    pub(crate) fn forget(&mut self, id: i64) {
        self.rows.remove(&id);
    }

    pub(crate) fn clear(&mut self) {
        self.rows.clear();
        self.stepped.clear();
    }
}

fn node<T: Inherits<Object> + GodotClass>(id: i64) -> Option<Gd<T>> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

impl Row {
    pub(crate) fn read(refs: &[i64], nums: &[f64; ROW_NUMS]) -> Option<Self> {
        let skin = match refs[4] {
            0 => None,
            id => Some(node(id)?),
        };
        let fore = match refs[6] {
            0 => None,
            id => Some(InstanceId::try_from_i64(id)?),
        };
        Some(Self {
            controller: node(refs[1])?,
            health: node(refs[2])?,
            mesh: node(refs[3])?,
            skin,
            held: node(refs[5])?,
            fore,
            nums: RowNums::read(nums),
            clip: None,
        })
    }

    /// What the body is drawn from this frame, or `None` when the script has to present it.
    fn drawn(&self, names: &Names) -> Option<DrawnRow> {
        let live = self.controller.is_instance_valid()
            && self.health.is_instance_valid()
            && self.mesh.is_instance_valid()
            && self.held.is_instance_valid()
            && self.skin.as_ref().is_none_or(|s| s.is_instance_valid())
            && self.fore.is_none_or(|f| f.lookup_validity());
        if !live
            || !self.mesh.is_inside_tree()
            || !self.mesh.is_visible()
            || !self.held.is_visible()
            || self.skin.as_ref().is_some_and(|s| !s.is_visible())
            || !self.health.get(&names.alive).try_to::<bool>().ok()?
        {
            return None;
        }
        let state = self
            .controller
            .get(&names.state)
            .try_to::<Gd<Object>>()
            .ok()?;
        let block = state
            .get(&names.block)
            .try_to::<PackedFloat64Array>()
            .ok()?;
        let pitch = state.get(&names.pitch).try_to::<f64>().ok()?;
        DrawnRow::read(block.as_slice(), pitch)
    }
}

#[godot_api(secondary)]
impl GSSimRemoteRender {
    /// Hands over a body the script has just presented and that has nothing left to change, until [method crowd_drop].
    /// [param refs] holds the instance ids of the body, its controller, health, body mesh, figure skin (0 for none),
    /// held gun and followed fore-end (0 for none); [param nums] the body's own yaw and roll in degrees, the held state
    /// bits, fire sequence, charge, windup, least time between clip steps, and the tag epoch its tag is quiet in (-1 for
    /// none). False, and no row, for one of them gone; a wrong length is an error too.
    #[func]
    fn crowd_arm(&mut self, refs: PackedInt64Array, nums: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimRemoteRender.crowd_arm");
        let refs = refs.as_slice();
        let Ok(nums) = <&[f64; ROW_NUMS]>::try_from(nums.as_slice()) else {
            godot_error!(
                "GSSimRemoteRender.crowd_arm: {} numbers, not {ROW_NUMS}",
                nums.len()
            );
            return false;
        };
        if refs.len() != ROW_REFS {
            godot_error!(
                "GSSimRemoteRender.crowd_arm: {} ids, not {ROW_REFS}",
                refs.len()
            );
            return false;
        }
        match Row::read(refs, nums) {
            Some(row) => {
                self.crowd.rows.insert(refs[0], row);
                true
            }
            None => {
                self.crowd.rows.remove(&refs[0]);
                false
            }
        }
    }

    /// Hands body [param id] back to the script: the least time between its clip steps as the crowd last thinned it,
    /// NaN when it was not armed.
    #[func]
    pub(crate) fn crowd_drop(&mut self, id: i64) -> f64 {
        crate::calls::hit("GSSimRemoteRender.crowd_drop");
        self.crowd
            .rows
            .remove(&id)
            .map_or(f64::NAN, |r| r.nums.min_dt)
    }

    /// Takes over the clip steps of armed body [param id] too, until [method crowd_drop]: [param motion] is the
    /// dictionary its figure picks a clip from, written here as it changes, and [param nums] the fire sequence its figure
    /// last saw, the body's own, whether it holds something swung, its stride (from x and z, whether that is set, the
    /// scale), dash and launch cooldowns and wall jumps as last seen (dash under 0 for never), the mode ids of water and
    /// ladders (-1 for none), and the motion's and the figure's own sprint. False for a body not armed; a wrong length is
    /// an error too.
    #[func]
    pub(crate) fn crowd_clip_arm(
        &mut self,
        id: i64,
        motion: VarDictionary,
        nums: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimRemoteRender.crowd_clip_arm");
        let Ok(nums) = <&[f64; CLIP_NUMS]>::try_from(nums.as_slice()) else {
            godot_error!(
                "GSSimRemoteRender.crowd_clip_arm: {} numbers, not {CLIP_NUMS}",
                nums.len()
            );
            return false;
        };
        let Some(r) = self.crowd.rows.get_mut(&id) else {
            return false;
        };
        r.clip = Some(Clip {
            row: ClipRow::read(nums),
            motion,
            last: None,
        });
        true
    }

    /// Hands body [param id]'s clip steps back, before [method crowd_drop]: the fire sequence its figure last saw, its
    /// stride (from x and z, whether that is set, the scale), dash, launch and wall jumps as last seen, and the velocity
    /// last strode with (x, y, z; NaN when no step was taken here). Empty for a body whose steps are not taken here.
    #[func]
    fn crowd_clip_drop(&mut self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.crowd_clip_drop");
        let clip = self.crowd.rows.get_mut(&id).and_then(|r| r.clip.take());
        let Some(Clip { row, last, .. }) = clip else {
            return PackedFloat64Array::new();
        };
        let from = row.stride.from.unwrap_or_default();
        let v = last.map_or([f32::NAN; 3], |m| m.velocity);
        PackedFloat64Array::from([
            row.fire_seq as f64,
            f64::from(from[0]),
            f64::from(from[1]),
            f64::from(row.stride.from.is_some()),
            row.stride.scale,
            row.dash,
            row.launch,
            row.walls as f64,
            f64::from(v[0]),
            f64::from(v[1]),
            f64::from(v[2]),
        ])
    }

    /// Hands the clip steps of [param body] back to its script, from where the rows left them, when it leaves the rows.
    #[func]
    pub(crate) fn crowd_clip_take_back(&mut self, mut body: Gd<Object>) {
        crate::calls::hit("GSSimRemoteRender.crowd_clip_take_back");
        body.set("_clip_armed", &false.to_variant());
        let s = self.crowd_clip_drop(body.instance_id().to_i64());
        let &[fire, x, z, seeded, scale, dash, launch, walls, vx, vy, vz] = s.as_slice() else {
            return;
        };
        body.set("_figure_fire_seq", &(fire as i64).to_variant());
        body.set(
            "_stride_from",
            &Vector3::new(x as f32, 0.0, z as f32).to_variant(),
        );
        body.set("_stride_seeded", &(seeded != 0.0).to_variant());
        body.set("_stride_scale", &scale.to_variant());
        body.set("_move_dash", &dash.to_variant());
        body.set("_move_launch", &launch.to_variant());
        body.set("_move_walls", &(walls as i64).to_variant());
        if !vx.is_nan() {
            body.set(
                "_stride_v",
                &Vector3::new(vx as f32, vy as f32, vz as f32).to_variant(),
            );
        }
    }

    /// Takes the clip steps due in the last [method crowd_step] for the bodies armed with [method crowd_clip_arm], before
    /// [method crowd_work], which then leaves them out. Five values each: the body's index in the crowd, its ground
    /// speed, the time its clip steps by, what is left for the script (1 its figure's aim is the fifth value, 2 its
    /// figure's sprint changed to the bit 4, 8 it swings, and in bits 4 and 5 a move it made: 1 dash, 2 launch, 3 wall
    /// jump) and the aim in radians. [param wrap] is the fire sequence's.
    #[func]
    fn crowd_clips(&mut self, wrap: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.crowd_clips");
        let mut out = Vec::new();
        let crowd = &mut self.crowd;
        for s in &mut crowd.stepped {
            if s.flags & WORK_STEPS == 0 {
                continue;
            }
            let Some(clip) = crowd.rows.get_mut(&s.id).and_then(|r| r.clip.as_mut()) else {
                continue;
            };
            s.flags &= !WORK_STEPS;
            let step = clip.row.step(&s.drawn, s.step, wrap);
            clip.write(step.motion);
            out.extend([
                s.at as f64,
                f64::from(step.speed),
                s.step,
                step.events as f64,
                step.motion.aim,
            ]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// Armed body [param id]'s tag is quiet in tag epoch [param epoch], -1 for not quiet.
    #[func]
    fn crowd_tag(&mut self, id: i64, epoch: i64) {
        crate::calls::hit("GSSimRemoteRender.crowd_tag");
        if let Some(r) = self.crowd.rows.get_mut(&id) {
            r.nums.tag_epoch = epoch;
        }
    }

    /// Presents every armed body of [param schedule] (`GSSimCrowdLod.schedule`'s rows: index in [param ids], delta,
    /// least time between clip steps or NaN): its mesh is turned as [method pose] does, its gun goes through
    /// [method held_due]'s gate and its figure through [method rest]'s. [param rules] are [method gate]'s;
    /// [param settings] holds whether a settled mesh is skipped, the retell frames and the fire sequence's wrap. Returns
    /// the rows left for the script: a body not armed, and one that is dead, hidden, on a wall or missing a node.
    /// Wrong lengths are an error and return [param schedule].
    #[func]
    pub(crate) fn crowd_step(
        &mut self,
        ids: PackedInt64Array,
        schedule: PackedFloat64Array,
        rules: PackedFloat64Array,
        settings: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.crowd_step");
        self.crowd.stepped.clear();
        let (triples, odd) = schedule.as_slice().as_chunks::<3>();
        let (Some(rules), &[skip, retell, wrap]) =
            (read_rules(rules.as_slice()), settings.as_slice())
        else {
            godot_error!(
                "GSSimRemoteRender.crowd_step: {} rules, {} settings",
                rules.len(),
                settings.len()
            );
            return schedule.clone();
        };
        if !odd.is_empty() {
            godot_error!(
                "GSSimRemoteRender.crowd_step: {} values, not rows of three",
                schedule.len()
            );
            return schedule.clone();
        }
        let ids = ids.as_slice();
        let crowd = &mut self.crowd;
        let names = crowd.names.get_or_insert_with(Names::new);
        crowd.ids.clear();
        self.inputs.clear();
        self.gate_inputs.clear();
        let mut left = Vec::with_capacity(schedule.len());
        for row in triples {
            let [at, delta, min_dt] = *row;
            let at = at as usize;
            let armed = ids
                .get(at)
                .and_then(|id| Some((*id, crowd.rows.get_mut(id)?)));
            // The thinning is kept first: the script takes it back with the body.
            let drawn = armed.and_then(|(id, r)| {
                r.nums.thin(min_dt);
                let drawn = r.drawn(names)?;
                Some((id, r, drawn))
            });
            let Some((id, r, drawn)) = drawn else {
                left.extend_from_slice(row);
                continue;
            };
            let turn = pose_basis(r.nums.turn(&drawn), r.nums.roll);
            if skip == 0.0 || !basis_equal_approx(&rows_of(&r.mesh.get_global_basis()), &turn) {
                r.mesh.set_global_basis(basis_of(&turn));
            }
            crowd.ids.push(id);
            crowd.stepped.push(Stepped {
                at,
                id,
                delta,
                flags: 0,
                step: 0.0,
                drawn,
            });
            self.inputs.push(r.nums.held());
            self.gate_inputs.push(r.nums.gate(&drawn, delta));
        }
        self.held.step_due(
            &crowd.ids,
            &self.inputs,
            |_| false,
            retell as i64,
            wrap as i64,
            &mut self.due,
        );
        for d in self.due.as_chunks::<2>().0 {
            if d[1] & 1 != 0 {
                crowd.stepped[d[0] as usize].flags |= WORK_TELL;
            }
        }
        self.rest
            .step(&mut self.gate, &crowd.ids, &self.gate_inputs, &rules);
        for (n, flags, step) in &self.rest.due {
            let s = &mut crowd.stepped[*n];
            s.flags |= *flags;
            s.step = *step;
        }
        PackedFloat64Array::from(left.as_slice())
    }

    /// The bodies the last [method crowd_step] presented that have anything for the script to do: four values each, its
    /// index in the crowd, flags (1 its clip steps, 2 it has work after its figure, 4 its gun is told again, 8 its tag is
    /// looked at), the game time its clip steps by and its delta. [param epoch] is the crowd's tag epoch, -1 when no tag
    /// is left quiet this frame. A body handed back since then has its tag looked at.
    #[func]
    fn crowd_work(&mut self, epoch: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.crowd_work");
        let mut out = Vec::new();
        let rows = &self.crowd.rows;
        for s in self.crowd.stepped.drain(..) {
            let tag = rows.get(&s.id).is_none_or(|r| r.nums.tag_due(epoch));
            let flags = s.flags | if tag { WORK_TAG } else { 0 };
            if flags != 0 {
                out.extend([s.at as f64, flags as f64, s.step, s.delta]);
            }
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// How many bodies are armed.
    #[func]
    fn crowd_armed(&self) -> i64 {
        crate::calls::hit("GSSimRemoteRender.crowd_armed");
        self.crowd.rows.len() as i64
    }
}
