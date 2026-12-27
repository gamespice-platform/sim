//! `GSSimRemoteRender`: game-fatal-contact's per-body render stages of `FcPlayer.present` (`r_held`, `r_tag`,
//! `r_anim`) for a whole frame of remote bodies in one call each (see `gs_sim_present::render`).
//!
//! `held` keeps every body's retell gate and shot sequence by instance id (until `forget`) and answers which guns
//! are told again and how many shots each fired; `place_tags` writes every name tag's screen-parallel transform
//! itself, skipping a tag that has not moved (`adopt_tag` takes one over from the script); `anim` computes the
//! figures' motion numbers from packed rows; `gate` keeps every body's anim gate and still test by instance id and
//! answers whose clip steps this present; `held_due` and `rest` are `held` and `gate` answering only the bodies with
//! something to do; `pose` turns every body mesh as `_pose_body` does, skipping one that
//! already has the turn; `watch_tag` and `step_tags` carry a settled tag from frame to frame, its size, fade and place, until
//! it has to appear or disappear; `crowd_step` and `crowd_work` carry a whole settled body (`remote_rows`).

use std::collections::HashMap;

use crate::remote_rows::CrowdRows;
use godot::prelude::*;
use gs_sim_present::gate::{AnimGate, GateIn, GateRules, GateSlot, RestGate};
use gs_sim_present::nametag::{TagLook, Verdict, distance, judge};
use gs_sim_present::pose::{basis_equal_approx, pose_basis};
use gs_sim_present::render::{
    AnimIn, HeldGate, HeldIn, HeldSlot, Rows, Stride, anim_one, stride_velocity, tag_basis,
    zero_approx,
};

/// Values per row of [method GSSimRemoteRender.anim]'s input and output.
const ANIM_IN: usize = 14;
const ANIM_OUT: usize = 7;
/// Values [method GSSimRemoteRender.stride_anim] adds to those rows.
const STRIDE_IN: usize = 5;
const STRIDE_OUT: usize = 4;
/// Values per row of [method GSSimRemoteRender.gate]'s input, and in its rules.
const GATE_IN: usize = 12;
const GATE_RULES: usize = 5;
/// Calls after which a tag not placed since is forgotten.
const TAG_KEEP: u64 = 256;

/// Where a tag was last put, and for which eye.
#[derive(Clone, Copy, Default)]
pub(crate) struct TagSlot {
    xf: Transform3D,
    eye: Vector3,
    pub placed: bool,
    used: u64,
}

/// A settled tag gs-sim carries by itself.
struct TagWatch {
    body: Gd<Node3D>,
    mesh: Option<Gd<Node3D>>,
    tag: Option<Gd<Node3D>>,
    lift: f32,
    opacity: f64,
    drawn: bool,
    /// The faintest its distance fade takes it ([method GSSimRemoteRender.keep_tag]).
    floor: f64,
}

fn xyz(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

impl TagWatch {
    /// The tag's point and scale and what it asks for, seen from [param eye]; `None` when a node it reads is hidden or gone.
    fn look(&self, eye: Vector3, look: &TagLook) -> Option<(Vector3, f64, Verdict)> {
        let here = self.body.get_global_position();
        let over = match &self.mesh {
            None => here,
            Some(m) if m.is_instance_valid() && m.is_visible_in_tree() => m.get_global_position(),
            Some(_) => return None,
        };
        let at = over + Vector3::new(0.0, self.lift, 0.0);
        let verdict = judge(
            self.drawn,
            self.opacity,
            look.opacity_floored(distance(xyz(eye), xyz(here)), self.floor),
        );
        Some((at, look.scale(distance(xyz(eye), xyz(at))), verdict))
    }
}

/// The render stages of one frame, with every body's held gate and tag placement kept between frames.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRemoteRender {
    pub(crate) held: HeldGate,
    pub(crate) inputs: Vec<HeldIn>,
    tags: HashMap<i64, TagSlot>,
    watches: HashMap<i64, TagWatch>,
    faded: Vec<f64>,
    calls: u64,
    written: Vec<f32>,
    posed: Vec<f32>,
    pub(crate) gate: AnimGate,
    pub(crate) gate_inputs: Vec<GateIn>,
    pub(crate) rest: RestGate,
    pub(crate) due: Vec<i64>,
    pub(crate) crowd: CrowdRows,
    pub(crate) closing: crate::remote_close::Closing,
}

/// One body's seven motion numbers from its row [param r], moving at [param velocity].
fn anim_row(r: &[f64], velocity: [f32; 3], wrap: i64) -> [f64; ANIM_OUT] {
    let f = |k: usize| r[k] as f32;
    let o = anim_one(
        &AnimIn {
            velocity,
            position: [f(3), f(4), f(5)],
            wall_normal: [f(6), f(7), f(8)],
            radius: r[9],
            pitch: r[10],
            previous_seq: r[11] as i64,
            seq: r[12] as i64,
            melee: r[13] != 0.0,
        },
        wrap,
    );
    [
        f64::from(o.speed),
        o.aim,
        f64::from(o.wall[0]),
        f64::from(o.wall[1]),
        f64::from(o.wall[2]),
        f64::from(o.wall[3]),
        f64::from(u8::from(o.swing)),
    ]
}

/// Places [param tag] at [param p] for the view (eye, screen basis), kept in [param tags]; the code [method GSSimRemoteRender.place_tags] answers.
fn place_one(
    tags: &mut HashMap<i64, TagSlot>,
    written: &mut Vec<f32>,
    tag: &mut Gd<Node3D>,
    p: Vector3,
    scale: f64,
    (eye, rows): (Vector3, &Rows),
    now: u64,
) -> i32 {
    let id = tag.instance_id().to_i64();
    let slot = tags.entry(id).or_insert(TagSlot {
        used: now,
        ..TagSlot::default()
    });
    slot.used = now;
    let (code, xf) = place_slot(slot, tag, p, scale, (eye, rows));
    if let Some(xf) = xf {
        for r in xf.basis.rows {
            written.extend_from_slice(&[r.x, r.y, r.z]);
        }
        written.extend_from_slice(&[p.x, p.y, p.z]);
    }
    code
}

/// Places `tag` at `p` for the view (eye, screen basis): the code [method GSSimRemoteRender.place_tags] answers, and the
/// transform written with code 1.
pub(crate) fn place_slot(
    slot: &mut TagSlot,
    tag: &mut Gd<Node3D>,
    p: Vector3,
    scale: f64,
    (eye, rows): (Vector3, &Rows),
) -> (i32, Option<Transform3D>) {
    if !tag.is_inside_tree() {
        tag.set_global_position(p);
        slot.placed = false;
        return (2, None);
    }
    if slot.placed
        && eye == slot.eye
        && p == slot.xf.origin
        && tag.get_global_transform() == slot.xf
    {
        return (0, None);
    }
    if zero_approx(xyz(eye - p)) {
        tag.set_global_position(p);
        slot.placed = false;
        return (2, None);
    }
    let xf = Transform3D::new(basis_of(&tag_basis(rows, scale)), p);
    tag.set_global_transform(xf);
    slot.xf = tag.get_global_transform();
    slot.eye = eye;
    slot.placed = true;
    (1, Some(xf))
}

/// `held`'s rows into [param into]; false on mismatched lengths, an error printed for [param what].
fn read_held(
    what: &str,
    ids: &[i64],
    rows: &[i64],
    charges: &[f64],
    into: &mut Vec<HeldIn>,
) -> bool {
    if rows.len() != ids.len() * 3 || charges.len() != ids.len() {
        godot_error!(
            "GSSimRemoteRender.{what}: {} ids, {} rows, {} charges",
            ids.len(),
            rows.len(),
            charges.len()
        );
        return false;
    }
    into.clear();
    for (r, c) in rows.as_chunks::<3>().0.iter().zip(charges) {
        into.push(HeldIn {
            remote: r[0] & 1 != 0,
            same: r[0] & 2 != 0,
            state: r[1],
            seq: r[2],
            charge: *c,
        });
    }
    true
}

/// `gate`'s rows into [param into], and its rules; `None` on mismatched lengths, an error printed for [param what].
fn read_gate(
    what: &str,
    ids: &[i64],
    rows: &[f64],
    rules: &[f64],
    into: &mut Vec<GateIn>,
) -> Option<GateRules> {
    if rows.len() != ids.len() * GATE_IN || rules.len() != GATE_RULES {
        godot_error!(
            "GSSimRemoteRender.{what}: {} ids, {} values, {} rules; want rows of {} and {} rules",
            ids.len(),
            rows.len(),
            rules.len(),
            GATE_IN,
            GATE_RULES
        );
        return None;
    }
    into.clear();
    for r in rows.as_chunks::<GATE_IN>().0 {
        into.push(GateIn {
            min_dt: r[0],
            key: [r[1] as f32, r[2] as f32, r[3] as f32, r[4] as f32],
            seq: r[5] as i64,
            windup: r[6],
            velocity: [r[7] as f32, r[8] as f32, r[9] as f32],
            alive: r[10] != 0.0,
            delta: r[11],
        });
    }
    read_rules(rules)
}

/// `gate`'s five rules; `None` for any other number of them.
pub(crate) fn read_rules(rules: &[f64]) -> Option<GateRules> {
    let &[enabled, every, still_hz, still_after, still_speed2] = rules else {
        return None;
    };
    Some(GateRules {
        enabled: enabled != 0.0,
        every: every as i64,
        still_hz,
        still_after,
        still_speed2,
    })
}

pub(crate) fn rows_of(b: &Basis) -> Rows {
    let r = |v: Vector3| [v.x, v.y, v.z];
    [r(b.rows[0]), r(b.rows[1]), r(b.rows[2])]
}

pub(crate) fn basis_of(r: &Rows) -> Basis {
    let v = |a: [f32; 3]| Vector3::new(a[0], a[1], a[2]);
    Basis::from_rows(v(r[0]), v(r[1]), v(r[2]))
}

#[godot_api]
impl GSSimRemoteRender {
    /// One frame of `_present_held`'s gate for every body of [param ids] (instance ids). [param rows] holds three
    /// per body: flags (1 remote, 2 the gun is the one last told and equipped), state (switching | reloading << 1
    /// | aiming << 2 | shown << 3) and fire sequence; [param charges] one per body. Returns one code per body,
    /// `fired << 1 | tell`; mismatched lengths are an error and return an empty array.
    #[func]
    fn held(
        &mut self,
        ids: PackedInt64Array,
        rows: PackedInt64Array,
        charges: PackedFloat64Array,
        retell: i64,
        wrap: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRemoteRender.held");
        let ids = ids.as_slice();
        if !read_held(
            "held",
            ids,
            rows.as_slice(),
            charges.as_slice(),
            &mut self.inputs,
        ) {
            return PackedInt64Array::new();
        }
        self.held.step(ids, &self.inputs, retell, wrap);
        PackedInt64Array::from(self.held.codes.as_slice())
    }

    /// [method held], answering only the guns with something to do: two per gun, its index in [param ids] and its code.
    /// A gun is left out when it is not told again, fired nothing, is shown, is not switching, and its flags lack 4
    /// (the script reads more of it each frame). Mismatched lengths are an error and return `[-1]`.
    #[func]
    fn held_due(
        &mut self,
        ids: PackedInt64Array,
        rows: PackedInt64Array,
        charges: PackedFloat64Array,
        retell: i64,
        wrap: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRemoteRender.held_due");
        let (ids, rows) = (ids.as_slice(), rows.as_slice());
        if !read_held("held_due", ids, rows, charges.as_slice(), &mut self.inputs) {
            return PackedInt64Array::from([-1].as_slice());
        }
        let watched = |n: usize| rows[n * 3] & 4 != 0;
        self.held
            .step_due(ids, &self.inputs, watched, retell, wrap, &mut self.due);
        PackedInt64Array::from(self.due.as_slice())
    }

    /// Body [param id]'s held gate: told, state, charge, seen sequence; empty if it has none.
    #[func]
    fn held_slot(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.held_slot");
        match self.held.slot(id) {
            Some(s) => PackedFloat64Array::from(
                [s.told as f64, s.state as f64, s.charge, s.seen as f64].as_slice(),
            ),
            None => PackedFloat64Array::new(),
        }
    }

    /// Starts body [param id]'s held gate from what the script told it last: [param told] frames since, the
    /// [param state] and [param charge] told, the fire sequence [param seen].
    #[func]
    fn held_seed(&mut self, id: i64, told: i64, state: i64, charge: f64, seen: i64) {
        crate::calls::hit("GSSimRemoteRender.held_seed");
        self.held.seed(
            id,
            HeldSlot {
                told,
                state,
                charge,
                seen,
            },
        );
    }

    /// Places every tag of [param tags] (`Node3D`s) at the point of [param at] with the scale of [param scales],
    /// parallel to the screen of a camera at [param eye] whose orthonormalized basis is [param basis], as
    /// `_place_health_tag` does. Returns one code per tag: 0 left where it was, 1 transform written, 2 only its
    /// position written (out of the tree, or the eye on the point), -1 not a `Node3D`.
    /// [method written_transforms] then holds the transform written for each code 1.
    #[func]
    fn place_tags(
        &mut self,
        tags: AnyArray,
        at: PackedVector3Array,
        scales: PackedFloat64Array,
        eye: Vector3,
        basis: Basis,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRemoteRender.place_tags");
        let (at, scales) = (at.as_slice(), scales.as_slice());
        let n = tags.len();
        if at.len() != n || scales.len() != n {
            godot_error!(
                "GSSimRemoteRender.place_tags: {} tags, {} points, {} scales",
                n,
                at.len(),
                scales.len()
            );
            return PackedInt32Array::new();
        }
        self.calls += 1;
        let now = self.calls;
        let rows = rows_of(&basis);
        self.written.clear();
        let mut codes = Vec::with_capacity(n);
        for (i, v) in tags.iter_shared().enumerate() {
            let Ok(mut tag) = v.try_to::<Gd<Node3D>>() else {
                codes.push(-1);
                continue;
            };
            codes.push(place_one(
                &mut self.tags,
                &mut self.written,
                &mut tag,
                at[i],
                scales[i],
                (eye, &rows),
                now,
            ));
        }
        if now.is_multiple_of(TAG_KEEP) {
            self.tags.retain(|_, s| now - s.used < TAG_KEEP);
        }
        PackedInt32Array::from(codes.as_slice())
    }

    /// Takes [param tag] over from the script's placement: its record ([param xf] as last written, the [param eye] it
    /// was placed for, and whether it is [param placed]) replaces whatever [method place_tags] kept, so the next
    /// placement skips or writes exactly as the script's own would. For a tag the script placed since the native stage
    /// last did (the stage was off, or the body was drawn outside a batch).
    #[func]
    fn adopt_tag(&mut self, tag: Gd<Node3D>, xf: Transform3D, eye: Vector3, placed: bool) {
        crate::calls::hit("GSSimRemoteRender.adopt_tag");
        let used = self.calls;
        self.tags.insert(
            tag.instance_id().to_i64(),
            TagSlot {
                xf,
                eye,
                placed,
                used,
            },
        );
    }

    /// Hands the settled tag of [param body] over to [method step_tags]: it floats [param lift] metres over [param mesh] (over the
    /// body without one) and was last told [param opacity]. A tag hidden by its distance is watched with [param drawn] false.
    #[func]
    fn watch_tag(
        &mut self,
        body: Gd<Node3D>,
        mesh: Option<Gd<Node3D>>,
        tag: Option<Gd<Node3D>>,
        lift: f64,
        opacity: f64,
        drawn: bool,
    ) {
        crate::calls::hit("GSSimRemoteRender.watch_tag");
        self.watches.insert(
            body.instance_id().to_i64(),
            TagWatch {
                body,
                mesh,
                tag,
                lift: lift as f32,
                opacity,
                drawn,
                floor: 0.0,
            },
        );
    }

    /// Keeps the watched tag of the body with instance [param id] no fainter than [param floor] (0 to 1) at any distance.
    /// Told after each [method watch_tag]; a body without a watched tag is left alone.
    #[func]
    fn keep_tag(&mut self, id: i64, floor: f64) {
        crate::calls::hit("GSSimRemoteRender.keep_tag");
        if let Some(w) = self.watches.get_mut(&id) {
            w.floor = floor;
        }
    }

    /// Takes the tag of the body with instance [param id] back.
    #[func]
    fn drop_tag(&mut self, id: i64) {
        crate::calls::hit("GSSimRemoteRender.drop_tag");
        self.watches.remove(&id);
    }

    /// Takes every watched tag back.
    #[func]
    fn drop_tags(&mut self) {
        crate::calls::hit("GSSimRemoteRender.drop_tags");
        self.watches.clear();
    }

    /// Places every watched tag for a camera at [param eye] with the orthonormalized [param basis], by [param look]: the base scale, its
    /// smallest and largest multiple, and the metres its fade starts and ends at. Returns the instance ids of the bodies whose tag needs
    /// the script, with one value each in [method faded_tags].
    #[func]
    fn step_tags(
        &mut self,
        eye: Vector3,
        basis: Basis,
        look: PackedFloat64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRemoteRender.step_tags");
        self.faded.clear();
        let &[base, scale_min, scale_max, fade_start, fade_end] = look.as_slice() else {
            godot_error!(
                "GSSimRemoteRender.step_tags: {} look values, want 5",
                look.len()
            );
            return PackedInt64Array::new();
        };
        let look = TagLook {
            base,
            scale_min,
            scale_max,
            fade_start,
            fade_end,
        };
        let rows = rows_of(&basis);
        let now = self.calls;
        let mut ids: Vec<i64> = Vec::new();
        let (tags, written, faded) = (&mut self.tags, &mut self.written, &mut self.faded);
        written.clear();
        self.watches.retain(|id, w| {
            if !w.body.is_instance_valid() {
                return false;
            }
            let seen = if w.body.is_inside_tree() {
                w.look(eye, &look)
            } else {
                None
            };
            let tag = w
                .tag
                .as_mut()
                .filter(|t| t.is_instance_valid() && t.is_inside_tree());
            let keep = match (seen, tag) {
                (Some((_, _, Verdict::Rest)), _) if !w.drawn => true,
                (Some((at, scale, verdict)), Some(tag)) if verdict != Verdict::Wake => {
                    place_one(tags, written, tag, at, scale, (eye, &rows), now);
                    if let Verdict::Fade(opacity) = verdict {
                        w.opacity = opacity;
                        ids.push(*id);
                        faded.push(opacity);
                    }
                    true
                }
                _ => false,
            };
            if !keep {
                ids.push(*id);
                faded.push(f64::NAN);
            }
            keep
        });
        PackedInt64Array::from(ids.as_slice())
    }

    /// Per body the last [method step_tags] returned: the opacity its tag now draws at, or NAN when the tag was taken off the watch and the
    /// script works it out again.
    #[func]
    fn faded_tags(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.faded_tags");
        PackedFloat64Array::from(self.faded.as_slice())
    }

    /// Twelve floats (basis rows, then origin) per tag the last [method place_tags] wrote a transform to, in order.
    #[func]
    fn written_transforms(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimRemoteRender.written_transforms");
        PackedFloat32Array::from(self.written.as_slice())
    }

    /// Turns every mesh of [param meshes] (`Node3D`s) as `_pose_body` does: [param angles] holds two script floats
    /// per mesh, the yaw (drawn plus the body's own) and the roll, in degrees. With [param skip], a mesh whose global
    /// basis is already `is_equal_approx` to the turn is left alone. Returns one code per mesh: 0 left, 1 basis
    /// written, -1 not a `Node3D`; mismatched lengths are an error and return an empty array.
    /// [method written_bases] then holds the basis written for each code 1.
    #[func]
    fn pose(
        &mut self,
        meshes: AnyArray,
        angles: PackedFloat64Array,
        skip: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRemoteRender.pose");
        let angles = angles.as_slice();
        let n = meshes.len();
        if angles.len() != n * 2 {
            godot_error!(
                "GSSimRemoteRender.pose: {} meshes, {} angles (two each)",
                n,
                angles.len()
            );
            return PackedInt32Array::new();
        }
        self.posed.clear();
        let mut codes = Vec::with_capacity(n);
        for (i, v) in meshes.iter_shared().enumerate() {
            let Ok(mut mesh) = v.try_to::<Gd<Node3D>>() else {
                codes.push(-1);
                continue;
            };
            let rows = pose_basis(angles[i * 2], angles[i * 2 + 1]);
            if skip && basis_equal_approx(&rows_of(&mesh.get_global_basis()), &rows) {
                codes.push(0);
                continue;
            }
            mesh.set_global_basis(basis_of(&rows));
            codes.push(1);
            for r in rows {
                self.posed.extend_from_slice(&r);
            }
        }
        PackedInt32Array::from(codes.as_slice())
    }

    /// Nine floats (the rows) per mesh the last [method pose] turned, in order.
    #[func]
    fn written_bases(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimRemoteRender.written_bases");
        PackedFloat32Array::from(self.posed.as_slice())
    }

    /// `_animate_figure`'s numbers for every body: [param rows] holds fourteen per body (velocity x y z, position
    /// x y z, wall normal x y z, radius, pitch in degrees, previous fire sequence, fire sequence, 1 for a melee
    /// hold). Returns seven per body: speed, aim (radians), wall plane normal x y z and d, 1 for a swing.
    #[func]
    fn anim(&self, rows: PackedFloat64Array, wrap: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.anim");
        let rows = rows.as_slice();
        if !rows.len().is_multiple_of(ANIM_IN) {
            godot_error!(
                "GSSimRemoteRender.anim: {} values, not rows of {}",
                rows.len(),
                ANIM_IN
            );
            return PackedFloat64Array::new();
        }
        let mut out = Vec::with_capacity(rows.len() / ANIM_IN * ANIM_OUT);
        for r in rows.as_chunks::<ANIM_IN>().0 {
            let velocity = [r[0] as f32, r[1] as f32, r[2] as f32];
            out.extend_from_slice(&anim_row(r, velocity, wrap));
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// [method anim] with `_stride_velocity` before it: [param rows] holds nineteen per body, [method anim]'s fourteen
    /// (the velocity as drawn), then the stride's last ground x and z, its state (1 has a last ground, 0 has none,
    /// -1 the velocity is cut already), its scale and the seconds since. Returns eleven per body: [method anim]'s
    /// seven, the stride velocity x y z and the new scale.
    #[func]
    fn stride_anim(&self, rows: PackedFloat64Array, wrap: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.stride_anim");
        const IN: usize = ANIM_IN + STRIDE_IN;
        let rows = rows.as_slice();
        if !rows.len().is_multiple_of(IN) {
            godot_error!(
                "GSSimRemoteRender.stride_anim: {} values, not rows of {}",
                rows.len(),
                IN
            );
            return PackedFloat64Array::new();
        }
        let mut out = Vec::with_capacity(rows.len() / IN * (ANIM_OUT + STRIDE_OUT));
        for r in rows.as_chunks::<IN>().0 {
            let s = &r[ANIM_IN..];
            let mut velocity = [r[0] as f32, r[1] as f32, r[2] as f32];
            let mut stride = Stride {
                from: (s[2] > 0.0).then_some([s[0] as f32, s[1] as f32]),
                scale: s[3],
            };
            if s[2] >= 0.0 {
                let at = [r[3] as f32, r[5] as f32];
                velocity = stride_velocity(&mut stride, velocity, at, s[4]);
            }
            out.extend_from_slice(&anim_row(r, velocity, wrap));
            out.extend(velocity.map(f64::from));
            out.push(stride.scale);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// One present of `_present_anim_gate` for every body of [param ids] (instance ids). [param rows] holds twelve
    /// per body: least step time (`_anim_min_dt`), yaw, pitch, crouch fraction, mode, fire sequence, wind-up,
    /// velocity x y z, 1 alive, delta. [param rules]: 1 gate enabled, presents between gated steps, still clip
    /// rate, still-after seconds, still speed squared. Returns one value per body: the game time its clip steps
    /// by, or NaN when it waits. Mismatched lengths are an error and return an empty array.
    #[func]
    fn gate(
        &mut self,
        ids: PackedInt64Array,
        rows: PackedFloat64Array,
        rules: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.gate");
        let ids = ids.as_slice();
        let Some(rules) = read_gate(
            "gate",
            ids,
            rows.as_slice(),
            rules.as_slice(),
            &mut self.gate_inputs,
        ) else {
            return PackedFloat64Array::new();
        };
        self.gate.step(ids, &self.gate_inputs, &rules);
        PackedFloat64Array::from(self.gate.steps.as_slice())
    }

    /// [method gate], answering only the bodies with anything left to present: three per body, its index in
    /// [param ids], flags (1 its clip steps, 2 it has work after the figure) and the game time the clip steps by. A
    /// body has work after the figure while [method rest_set] says so and while it is dead. Mismatched lengths are an
    /// error and return `[-1]`.
    #[func]
    fn rest(
        &mut self,
        ids: PackedInt64Array,
        rows: PackedFloat64Array,
        rules: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.rest");
        let ids = ids.as_slice();
        let Some(rules) = read_gate(
            "rest",
            ids,
            rows.as_slice(),
            rules.as_slice(),
            &mut self.gate_inputs,
        ) else {
            return PackedFloat64Array::from([-1.0].as_slice());
        };
        self.rest
            .step(&mut self.gate, ids, &self.gate_inputs, &rules);
        let mut out = Vec::with_capacity(self.rest.due.len() * 3);
        for (n, flags, step) in &self.rest.due {
            out.extend([*n as f64, *flags as f64, *step]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// Whether body [param id] has work after its figure while alive, for [method rest]: told when it changes.
    #[func]
    fn rest_set(&mut self, id: i64, wants: bool) {
        crate::calls::hit("GSSimRemoteRender.rest_set");
        self.rest.set(id, wants);
    }

    /// Body [param id]'s anim gate: owed, phase, frames, still key x y z w, still sequence, still time; empty if it
    /// has none.
    #[func]
    fn gate_slot(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRemoteRender.gate_slot");
        match self.gate.slot(id) {
            Some(s) => {
                let k = s.still_key.map(f64::from);
                PackedFloat64Array::from(
                    [
                        s.owed,
                        s.phase,
                        s.frames as f64,
                        k[0],
                        k[1],
                        k[2],
                        k[3],
                        s.still_seq as f64,
                        s.still_for,
                    ]
                    .as_slice(),
                )
            }
            None => PackedFloat64Array::new(),
        }
    }

    /// Starts body [param id]'s anim gate from the script's counters, in [method gate_slot]'s order.
    /// Fewer than nine values is an error and leaves the gate as it was.
    #[func]
    fn gate_seed(&mut self, id: i64, slot: PackedFloat64Array) {
        crate::calls::hit("GSSimRemoteRender.gate_seed");
        let v = slot.as_slice();
        if v.len() != 9 {
            godot_error!("GSSimRemoteRender.gate_seed: {} values, not 9", v.len());
            return;
        }
        self.gate.seed(
            id,
            GateSlot {
                owed: v[0],
                phase: v[1],
                frames: v[2] as i64,
                still_key: [v[3] as f32, v[4] as f32, v[5] as f32, v[6] as f32],
                still_seq: v[7] as i64,
                still_for: v[8],
            },
        );
    }

    /// Forgets body [param id]'s held gate, anim gate and crowd row. The caller forgets every body it freed: a gate is kept
    /// until then, however long the body goes undrawn.
    #[func]
    fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimRemoteRender.forget");
        self.held.forget(id);
        self.gate.forget(id);
        self.rest.forget(id);
        self.crowd.forget(id);
    }

    /// Forgets every body's held gate, anim gate and crowd row, and every tag's placement; watched tags stay watched.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimRemoteRender.reset");
        self.held.clear();
        self.gate.clear();
        self.rest.clear();
        self.crowd.clear();
        self.tags.clear();
        self.written.clear();
        self.posed.clear();
    }
}
