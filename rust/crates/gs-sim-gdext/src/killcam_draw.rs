//! `GSSimKillcamPoses.draw`: every body of one replayed kill view frame placed and posed in one call: gs-replay's
//! `GSKillcamHost.pose` loop with Fatal Contact's `place_body`, `apply_pose` and the still part of `replay_events`, and
//! gs-player-char's `pose_apply`, which are the specification. A body that needs any script (another script, a hidden
//! head, one the live game had hidden) is left untouched for them, as are the killer and the victim.

use godot::builtin::VarArray;
use godot::classes::{Node3D, Script, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform, lerp_f32};

use crate::figure::{GSSimLegs, xf};
use crate::figure_crowd::{Part, floor_under, num, on, part};
use crate::figure_steps::GSSimFigureSteps;
use crate::figure_ticks::GSSimFigureTicks;
use crate::killcam_hold;
use crate::killcam_poses::GSSimKillcamPoses;
use crate::killview_roster::names;
use crate::pose;
use crate::roster_tick::{field, put};
use crate::world_hold::gt;

/// Columns of a state row.
const ALIVE: usize = 3;
const WEAPON: usize = 5;
const FIRE_SEQ: usize = 7;
const FIRE_KIND: usize = 8;

/// `GSKillcamHost.CULL_NEAR`, squared, and how high a body is looked for.
const NEAR2: f64 = 25.0;
const MIDDLE: f32 = 0.9;

const LEGS_CLASS: &str = "GSHumanoidLegs";
const UNLIFTED: [&str; 3] = ["swim", "climb", "dead"];
const AIRBORNE: [&str; 2] = ["jump", "fall"];

names! {
    // The host.
    _nodes, always_posed, touched, _again,
    // The player.
    body_mesh, figure, held, replaying_gun, mirrored, mirror_weapon, mirror_fitted, _held_fitted, arsenal,
    _fore_gun, _fore_found, _fore_own, _fore_node, _fore_figure, _id, killcam_seen_seq,
    // The figure.
    hide_head, _worn, _skeleton, _model, _skel_to_model, _floor_ankles, _motion, legs, _n, wall_run, move_pose, weight,
    state, seated, driving, downed, _lift_was, _lift_allowed, _lift_mask, _lift_reach, floor_mask, floor_reach,
    floor_lift, height, _swim_pitch, _prop_pitch, _own_back, _flight_drop, _model_basis, _model_origin, _frame_tf_ok,
    _tick_slot, _tick_native, _step_slot, _step_native,
    // `GSHumanoidPoseRecord._root_bones`' metas on the skeleton.
    pose_roots, pose_roots_n,
}

thread_local! {
    static NAMES: std::rc::Rc<Names> = std::rc::Rc::new(Names::new());
}

/// What one frame draws every body from.
struct Frame {
    alpha: f64,
    /// Poses held before and after, and the way between them; none when no pose is recorded.
    poses: Option<(VarDictionary, VarDictionary, f64)>,
    /// The replay camera's origin, forward and the cosine of its half angle.
    cull: Option<(Vector3, Vector3, f64)>,
    always: VarDictionary,
    placed: VarDictionary,
    weapons: VarDictionary,
    sprites: bool,
}

/// A body's checked parts.
struct Body {
    node: Gd<Node3D>,
    figure: Gd<Node3D>,
    skeleton: Gd<Skeleton3D>,
    model: Gd<Node3D>,
    legs: Gd<GSSimLegs>,
    walls: [Gd<Object>; 2],
    roots: PackedInt32Array,
}

#[godot_api(secondary)]
impl GSSimKillcamPoses {
    /// Places and poses the bodies of [param host]'s last sample between their rows. [param drawn] is the poses' sample,
    /// [param cull] the host's cull view and [param game] the game's own: where each body was last put (player instance
    /// id -> [feet, yaw]), gun names by their row number, and whether guns are drawn as sprites. Fills [param left]
    /// with what is the script's: true for a body it must draw, false for one that only needs its event. Returns how
    /// many were placed but not posed, out of view, or -1 when the host holds no sample.
    #[func]
    fn draw(
        &mut self,
        host: Gd<Object>,
        drawn: VarDictionary,
        cull: VarArray,
        game: VarArray,
        mut left: VarDictionary,
    ) -> i64 {
        crate::calls::hit("GSSimKillcamPoses.draw");
        let n = NAMES.with(std::rc::Rc::clone);
        self.trim();
        let again: VarArray = field(&host, &n._again).unwrap_or_default();
        let Some((sample, killer, victim)) = sample_of(&again) else {
            return -1;
        };
        let dict = |d: &VarDictionary, key: &str| -> VarDictionary {
            d.get(key)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .unwrap_or_default()
        };
        let (a, b) = (dict(&sample, "a"), dict(&sample, "b"));
        let frame = Self::frame(&n, &host, &sample, &drawn, &cull, &game);
        let nodes: VarDictionary = field(&host, &n._nodes).unwrap_or_default();
        let touched: VarDictionary = field(&host, &n.touched).unwrap_or_default();
        let mut culled = 0;
        for (id, after) in b.iter_shared() {
            if id == killer || id == victim {
                left.set(&id, true);
                continue;
            }
            let player = nodes.get(&id).and_then(|v| v.try_to::<Gd<Object>>().ok());
            let rows = after.try_to::<VarArray>().ok().and_then(|after| {
                let before = a
                    .get(&id)
                    .map_or(Some(after.clone()), |v| v.try_to().ok())?;
                Some((before, after))
            });
            let done = player.zip(rows).and_then(|(mut p, (before, after))| {
                let body = self.body(&n, &p, &touched)?;
                body.draw(&n, &mut p, &id, &before, &after, &frame)
                    .map(|unseen| (p, before, after, unseen))
            });
            let Some((p, before, after, unseen)) = done else {
                left.set(&id, true);
                continue;
            };
            culled += i64::from(unseen);
            let row = if frame.alpha >= 0.5 { after } else { before };
            if quiet(&n, &p, &row, &frame).is_none() {
                left.set(&id, false);
            }
        }
        culled
    }
}

/// `_again` as `pose` keeps it: the sample, the killer's id and the victim's.
fn sample_of(again: &VarArray) -> Option<(VarDictionary, Variant, Variant)> {
    Some((again.get(0)?.try_to().ok()?, again.get(1)?, again.get(2)?))
}

impl GSSimKillcamPoses {
    fn frame(
        n: &Names,
        host: &Gd<Object>,
        sample: &VarDictionary,
        drawn: &VarDictionary,
        cull: &VarArray,
        game: &VarArray,
    ) -> Frame {
        let view = || {
            Some((
                cull.get(0)?.try_to().ok()?,
                cull.get(1)?.try_to().ok()?,
                number(&cull.get(2)?)?,
            ))
        };
        let poses = || {
            let a: VarDictionary = drawn.get("a")?.try_to().ok()?;
            let b: VarDictionary = drawn.get("b")?.try_to().ok()?;
            Some((a, b, drawn.get("alpha").and_then(|v| number(&v))?))
        };
        let given = |i: usize| -> VarDictionary {
            game.get(i)
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default()
        };
        Frame {
            alpha: sample.get("alpha").and_then(|v| number(&v)).unwrap_or(0.0),
            poses: poses(),
            cull: view(),
            always: field(host, &n.always_posed).unwrap_or_default(),
            placed: given(0),
            weapons: given(1),
            sprites: game.get(2).is_some_and(|v| v.booleanize()),
        }
    }

    /// The body's parts, or none when any of it is another script's to draw.
    fn body(&mut self, n: &Names, p: &Gd<Object>, touched: &VarDictionary) -> Option<Body> {
        if !self.known(p, 0) {
            return None;
        }
        let was: VarArray = touched.get(&p.to_variant())?.try_to().ok()?;
        if !was.get(1)?.booleanize() {
            return None;
        }
        let node: Gd<Node3D> = field(p, &n.body_mesh)?;
        let figure: Gd<Node3D> = field(p, &n.figure)?;
        let f = figure.clone().upcast::<Object>();
        if !self.known(&f, 1)
            || !node.is_inside_tree()
            || !figure.is_inside_tree()
            || on(&f, &n.hide_head)?
            || !f.get(&n._worn).is_nil()
        {
            return None;
        }
        let skeleton: Gd<Skeleton3D> = field(&f, &n._skeleton)?;
        if skeleton.get_meta(&n.pose_roots_n).try_to::<i64>().ok()?
            != i64::from(skeleton.get_bone_count())
        {
            return None;
        }
        let legs = part(&f, &n.legs)?;
        if !self.stock_legs(&legs) {
            return None;
        }
        Some(Body {
            roots: skeleton.get_meta(&n.pose_roots).try_to().ok()?,
            model: field(&f, &n._model)?,
            legs: field(&legs, &n._n)?,
            walls: [part(&f, &n.wall_run)?, part(&f, &n.move_pose)?],
            node,
            figure,
            skeleton,
        })
    }

    fn stock_legs(&mut self, legs: &Gd<Object>) -> bool {
        let id = legs.instance_id();
        if self.checked.contains(&id) {
            return true;
        }
        let stock = legs
            .get_script()
            .is_some_and(|s: Gd<Script>| s.get_global_name() == LEGS_CLASS);
        if stock {
            self.checked.insert(id);
        }
        stock
    }
}

/// A script number, whole or not.
fn number(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

/// `lerp_angle`.
fn lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let turn = std::f64::consts::TAU;
    let apart = (to - from) % turn;
    from + ((2.0 * apart) % turn - apart) * weight
}

/// Marks row `row` held; whether it was recorded with a hand off the gun, its bone count negative.
fn unmark(row: &mut PackedFloat32Array) -> bool {
    let unheld = row.as_slice().first().is_some_and(|&bones| bones < 0.0);
    if unheld {
        let bones = &mut row.as_mut_slice()[0];
        *bones = -*bones;
    }
    unheld
}

impl Body {
    /// Places the body and, alive and in view, poses it. Whether it was culled, or none with nothing written.
    fn draw(
        mut self,
        n: &Names,
        p: &mut Gd<Object>,
        id: &Variant,
        before: &VarArray,
        after: &VarArray,
        frame: &Frame,
    ) -> Option<bool> {
        let at = |row: &VarArray| row.get(0)?.try_to::<Vector3>().ok();
        let turned = |row: &VarArray| Some(number(&row.get(1)?)?.to_radians());
        let (from, to) = (at(before)?, at(after)?);
        let w = frame.alpha as f32;
        let feet = Vector3::new(
            lerp_f32(from.x, to.x, w),
            lerp_f32(from.y, to.y, w),
            lerp_f32(from.z, to.z, w),
        );
        let yaw = lerp_angle(turned(before)?, turned(after)?, frame.alpha).to_degrees();
        let row = if frame.alpha >= 0.5 { after } else { before };
        let alive = row.get(ALIVE)?.booleanize();
        let unseen = alive && frame.unseen(id, feet);
        let rows = if alive && !unseen {
            frame.rows(id)?
        } else {
            None
        };
        let hold = if rows.as_ref().is_some_and(|rows| rows.3) {
            killcam_hold::gather(&self.figure.clone().upcast(), &self.skeleton)?
        } else {
            None
        };
        self.place(p, feet, yaw, alive, &frame.placed);
        if let Some((a, b, alpha, _)) = rows
            && pose::blend(
                &mut self.skeleton,
                &mut self.model,
                a.as_slice(),
                b.as_slice(),
                alpha,
                self.roots.as_slice(),
            )
        {
            if let Some(hold) = hold {
                hold.draw(&self.model, &self.skeleton);
            }
            self.floor(n);
        }
        Some(unseen)
    }

    /// `place_body`.
    fn place(
        &mut self,
        p: &Gd<Object>,
        feet: Vector3,
        yaw: f64,
        alive: bool,
        placed: &VarDictionary,
    ) {
        let key = p.instance_id().to_i64();
        let mut placed = placed.clone();
        self.node.set_visible(alive);
        if !alive {
            placed.remove(key);
            return;
        }
        let last = placed.get(key).and_then(|v| v.try_to::<VarArray>().ok());
        let same = last.is_some_and(|l| {
            l.get(0)
                .is_some_and(|v| v.try_to::<Vector3>().ok() == Some(feet))
                && l.get(1).and_then(|v| number(&v)) == Some(yaw)
        });
        if same && self.node.get_global_position() == feet {
            return;
        }
        self.node.set_global_position(feet);
        let turn = Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw.to_radians() as f32);
        self.node.set_global_basis(gt(turn).basis);
        placed.set(key, &varray![feet, yaw]);
        self.figure.set_position(Vector3::ZERO);
    }

    /// `_apply_floor` with no time gone by.
    fn floor(&mut self, n: &Names) {
        let mut f = self.figure.clone().upcast::<Object>();
        let state = field::<StringName>(&f, &n.state).unwrap_or_default();
        let is = |states: &[&str]| states.iter().any(|s| state == *s);
        let down = |name: &StringName| on(&f, name).unwrap_or(false);
        let unlifted = is(&UNLIFTED);
        let carried = down(&n.seated) || down(&n.driving);
        let motion: VarDictionary = field(&f, &n._motion).unwrap_or_default();
        let grounded = !carried
            && !down(&n.downed)
            && !unlifted
            && !is(&AIRBORNE)
            && motion.get("on_floor").is_none_or(|v| v.booleanize())
            && !motion.get("wall_running").is_some_and(|v| v.booleanize())
            && self
                .walls
                .iter()
                .all(|part| num(part, &n.weight).unwrap_or(0.0) <= 0.0);
        self.lift(n, &mut f, !carried && !unlifted);
        put(&mut f, &StringName::from("_floor_did"), 0_i64);
        if !grounded {
            return;
        }
        let ankles: PackedFloat32Array = field(&f, &n._floor_ankles).unwrap_or_default();
        let bones: Transform3D = field(&f, &n._skel_to_model).unwrap_or_default();
        let to_figure = gt(xf(&self.model.get_transform()).mul(&xf(&bones)));
        let raised = num(&f, &n.floor_lift).unwrap_or(0.0);
        self.legs
            .bind_mut()
            .on_floor(Some(self.skeleton.clone()), to_figure, ankles, raised);
    }

    /// `_lift_body`.
    fn lift(&self, n: &Names, f: &mut Gd<Object>, allowed: bool) {
        let at = self.figure.get_global_position();
        let mask: i64 = field(f, &n.floor_mask).unwrap_or(0);
        let reach = num(f, &n.floor_reach).unwrap_or(0.0);
        if field::<Vector3>(f, &n._lift_was) == Some(at)
            && at.is_finite()
            && on(f, &n._lift_allowed) == Some(allowed)
            && field::<i64>(f, &n._lift_mask) == Some(mask)
            && num(f, &n._lift_reach) == Some(reach)
        {
            return;
        }
        // The lists' own copies of where the floor was last looked for, as `_lift_at`'s setter tells them.
        put(f, &n._lift_was, at);
        let slot = |name: &StringName| field::<i32>(f, name).filter(|&slot| slot >= 0);
        let ticks = field::<Gd<GSSimFigureTicks>>(f, &n._tick_native).zip(slot(&n._tick_slot));
        let steps = field::<Gd<GSSimFigureSteps>>(f, &n._step_native).zip(slot(&n._step_slot));
        if let Some((mut list, slot)) = ticks {
            list.bind_mut().settle(slot, at);
        }
        if let Some((mut list, slot)) = steps {
            list.bind_mut().settle(slot, at);
        }
        put(f, &n._lift_allowed, allowed);
        put(f, &n._lift_mask, mask);
        put(f, &n._lift_reach, reach);
        let lift = if allowed {
            floor_under(&self.figure, at, mask, reach)
        } else {
            0.0
        };
        if num(f, &n.floor_lift) == Some(lift) {
            return;
        }
        put(f, &n.floor_lift, lift);
        self.model
            .clone()
            .set_transform(model_transform(n, f, lift));
        put(f, &n._frame_tf_ok, false);
    }
}

/// `_model_transform`.
fn model_transform(n: &Names, f: &Gd<Object>, lift: f64) -> Transform3D {
    let read = |name: &StringName| num(f, name).unwrap_or(0.0);
    let moved = |origin: Vec3| Xform {
        origin,
        ..Xform::IDENTITY
    };
    let hips = (read(&n.height) * 0.55) as f32;
    let tilt = Xform::from_axis_angle(
        Vec3::new(1.0, 0.0, 0.0),
        -(read(&n._swim_pitch) + read(&n._prop_pitch)) as f32,
    );
    let about = moved(Vec3::new(0.0, hips, 0.0))
        .mul(&tilt)
        .mul(&moved(Vec3::new(-0.0, -hips, -0.0)));
    let raised = Vec3::new(
        0.0,
        (lift - read(&n._flight_drop)) as f32,
        read(&n._own_back) as f32,
    );
    let own = Transform3D::new(
        field(f, &n._model_basis).unwrap_or_default(),
        field(f, &n._model_origin).unwrap_or_default(),
    );
    gt(moved(raised).mul(&about).mul(&xf(&own)))
}

impl Frame {
    /// `_unseen`, for a body the game does not ask to be posed always.
    fn unseen(&self, id: &Variant, feet: Vector3) -> bool {
        let Some((eye, forward, half)) = self.cull else {
            return false;
        };
        if self.always.contains_key(id) {
            return false;
        }
        let d = feet + Vector3::new(0.0, MIDDLE, 0.0) - eye;
        let len2 = f64::from(d.length_squared());
        len2 >= NEAR2 && f64::from(forward.dot(d)) < half * len2.sqrt()
    }

    /// The two poses to draw body `id` between, and whether either had a hand off the gun: none inside when it has none, none at all when the script must.
    #[allow(clippy::type_complexity)]
    fn rows(
        &self,
        id: &Variant,
    ) -> Option<Option<(PackedFloat32Array, PackedFloat32Array, f64, bool)>> {
        let Some((a, b, alpha)) = &self.poses else {
            return Some(None);
        };
        let (Some(a), Some(b)) = (
            a.get(id).or_else(|| b.get(id)),
            b.get(id).or_else(|| a.get(id)),
        ) else {
            return Some(None);
        };
        let (mut a, mut b): (PackedFloat32Array, PackedFloat32Array) =
            (a.try_to().ok()?, b.try_to().ok()?);
        let unheld = unmark(&mut a) | unmark(&mut b);
        Some(Some((a, b, *alpha, unheld)))
    }
}

/// Nothing for `replay_events` to do: the gun in the hands is the row's, drawn as it should be, and no new shot.
fn quiet(n: &Names, p: &Gd<Object>, row: &VarArray, frame: &Frame) -> Option<()> {
    let held = part(p, &n.held);
    if row.len() > WEAPON {
        let shown = held.as_ref().map(|h| h.get("visible").booleanize());
        if row.get(ALIVE)?.booleanize() {
            let named = frame.weapons.get(number(&row.get(WEAPON)?)? as i64);
            let gun: StringName = named.and_then(|v| v.try_to().ok()).unwrap_or_default();
            if !gun.is_empty() {
                let shows = on(p, &n.replaying_gun)? && shown? != frame.sprites;
                (shows && wears(n, p, held.as_ref()?, &gun)?).then_some(())?;
            }
        } else if on(p, &n.replaying_gun)? && shown == Some(true) {
            return None;
        }
    }
    if row.len() > FIRE_KIND {
        let seq = number(&row.get(FIRE_SEQ)?)? as i64;
        let seen = p.has_meta(&n.killcam_seen_seq)
            && p.get_meta(&n.killcam_seen_seq).try_to::<i64>().ok() == Some(seq);
        seen.then_some(())?;
    }
    Some(())
}

/// The gun held is `gun`, fitted as the player's, with the hand on its fore-end: `replay_gun` would change nothing.
fn wears(n: &Names, p: &Gd<Object>, held: &Gd<Object>, gun: &StringName) -> Option<bool> {
    if field::<StringName>(held, &n._id)? != *gun || field::<StringName>(p, &n._fore_gun)? != *gun {
        return Some(false);
    }
    if on(p, &n.mirrored)? {
        if field::<StringName>(p, &n.mirror_weapon)? == *gun
            && p.get(&n.mirror_fitted) != p.get(&n._held_fitted)
        {
            return Some(false);
        }
    } else if !p.get(&n.arsenal).is_nil() {
        return Some(false);
    }
    // A freed node reads as neither one nor none.
    let node = |name: &StringName| p.get(name).try_to::<Part>().ok();
    let own = node(&n._fore_own)?;
    if on(p, &n._fore_found)? && own.is_none() {
        return Some(false);
    }
    Some(own == node(&n._fore_node)? && node(&n.figure)? == node(&n._fore_figure)?)
}
