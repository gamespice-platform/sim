//! `GSSimFcOwnView`: where Fatal Contact's camera and the body under it stand each frame (`game/fc_player.gd`), and the
//! turn of every drawn body. Bodies presented inside the frame's batch queue their turn here and are turned by one
//! call. Nothing is bound across a script call.

use crate::camera_probe::GSSimCameraProbe;
use crate::fc_client::held::{self, GSSimFcHeld};
use crate::killview_roster::names;
use crate::player_controller::view_motion::GSSimFpsViewMotion;
use crate::player_controller::wall_probe;
use crate::remote_render::{basis_of, rows_of};
use crate::roster_tick::{field, put, vec3};
use crate::stock::Stock;
use godot::classes::{Camera3D, Script};
use godot::prelude::*;
use gs_sim_present::pose::{basis_equal_approx, deg_to_rad, pose_basis};
use gs_sim_present::rows::DrawnRow;
use std::rc::Rc;

/// The most the view may roll in total, in degrees: the movement roll (strafe, slide, wall run), the camera shake and a
/// hit's flinch each stay small alone, but summed they stacked to a canted view. All of them decay, so this only bounds
/// the peak.
const ROLL_TOTAL_LIMIT_DEG: f64 = 6.0;
/// The most the view may look up or down in total, in degrees. The look alone stops at the poles, but the recoil punch,
/// the landing nod and the scope breath are added on top: past 90 the camera flips over the zenith.
const PITCH_TOTAL_LIMIT_DEG: f64 = 89.0;
/// The third-person camera's place behind the eye, in the view's own axes: right, up, back.
const THIRD_PERSON_OFFSET: Vector3 = Vector3::new(0.45, 0.35, 2.6);
/// How far behind the eye your own body is drawn, in metres: far enough that the chest under a hidden neck stays out of
/// the near plane.
const BACK: f64 = 0.18;
/// The same with only the legs drawn: nothing above the belly reaches the near plane, and further back the feet leave
/// the view.
const BACK_LEGS: f64 = 0.0;
/// Extra metres your own body trails while you are in the air: the jump clip tucks the knee and shoe up to eye height,
/// and they showed as a slab in front of the camera at the top of every jump.
const AIRBORNE_BACK: f64 = 0.7;
/// The view pitch (degrees down) your own body starts stepping back at and the one it is all the way back by, at the
/// narrow view (vertical fov, setting 100) and the wide one (setting 120), blended between. The step is over before the
/// feet come into view, so they stand in one place however far down you look.
const LOOK_DOWN_VIEW: [f64; 2] = [84.0, 104.0];
const LOOK_DOWN_FROM: [f64; 2] = [24.0, 10.0];
const LOOK_DOWN_FULL: [f64; 2] = [50.0, 40.0];
const LOOK_DOWN_SHARE: [f64; 2] = [1.0, 1.55];
/// Degrees of wall-run lean or turn below which the lean counts as eased out.
const POSE_SETTLED_DEG: f32 = 1e-3;
/// How far to either side, and how high over the feet, a run's wall is looked for.
const WALL_REACH: f32 = 1.0;
const WALL_CHEST: f32 = 1.0;
/// The figure's `first_person`: whole (seen from outside), only the legs, or all but the head.
const VIEW_WHOLE: i64 = 0;
const VIEW_LEGS: i64 = 1;
const VIEW_BODY: i64 = 2;
/// The render layer of the shadow-only copy of your own body (19): the eye and its flashlight leave it out.
const OWN_SHADOW_BIT: u32 = 1 << 18;
const YAW: usize = 12;
const WALL_RUN_TIME: usize = 22;
const WALL_NORMAL: usize = 27;

names! {
    _base_fov, _f, _fell, _first_person, _held_side, _make_body_motion, _make_first_person, _make_third_person_probe,
    _own_shadow_figure, _scope_breath, _tp_probe, _view_fov_scale, apply, arsenal, attach_body_mesh, avatar,
    chase_view,
    body_mesh, body_motion, camera, camera_motion, camera_offset, camera_roll, collision_mask, controller, eye_height,
    eye_position, figure, first_person, first_person_look_down_back, held, held_side, id,
    is_alive, look_down_back_override, motor, native, own_body_mode,
    own_shadow_layers, pitch, pose_skip_enabled, position, recoil_view, reload_hides_body, reset, resolve,
    restore, state, third_person, third_person_mask,
    tunables, view, wall_normal,
}

struct Turned {
    mesh: Gd<Node3D>,
    yaw: f64,
    roll: f64,
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFcOwnView {
    names: Option<Rc<Names>>,
    /// The turns of the frame's batched bodies.
    queue: Vec<Turned>,
}

fn names_of(this: &mut Gd<GSSimFcOwnView>) -> Rc<Names> {
    this.bind_mut()
        .names
        .get_or_insert_with(|| Rc::new(Names::new()))
        .clone()
}

fn yes(obj: &Gd<Object>, name: &StringName) -> bool {
    field(obj, name).unwrap_or(false)
}

fn real(obj: &Gd<Object>, name: &StringName) -> f64 {
    field(obj, name).unwrap_or(0.0)
}

fn ask<T: FromGodot>(of: &Gd<Object>, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to_relaxed().ok()
}

fn mix(ends: [f64; 2], t: f64) -> f64 {
    ends[0] + (ends[1] - ends[0]) * t
}

fn yawed(yaw_deg: f64) -> Basis {
    Basis::from_axis_angle(Vector3::UP, deg_to_rad(yaw_deg) as f32)
}

/// The camera's roll, radians: shake and flinch (radians) plus the movement's (degrees), bounded.
fn roll_of(effects: f64, motion_deg: f64) -> f64 {
    let most = deg_to_rad(ROLL_TOTAL_LIMIT_DEG);
    (effects + deg_to_rad(motion_deg)).clamp(-most, most)
}

/// The camera's pitch, radians: the look plus the view effects (degrees), held short of the poles.
fn pitch_of(pitch_deg: f64, effects_deg: f64) -> f64 {
    deg_to_rad((pitch_deg + effects_deg).clamp(-PITCH_TOTAL_LIMIT_DEG, PITCH_TOTAL_LIMIT_DEG))
}

/// Where the player's own body stands behind the eye for a view pitch in degrees (negative is down).
fn back_of(player: &Gd<Object>, pitch: f64, k: &Names) -> f64 {
    let whole = field::<i64>(player, &k.own_body_mode).unwrap_or(0) >= 2;
    let down = (-pitch).clamp(0.0, 90.0);
    let forced = field::<f64>(player, &k.look_down_back_override).unwrap_or(-1.0);
    let extra = if forced < 0.0 {
        real(player, &k.first_person_look_down_back)
    } else {
        forced
    };
    let fov = field::<Gd<Camera3D>>(player, &k.camera)
        .map_or(LOOK_DOWN_VIEW[0], |c| f64::from(c.get_fov()));
    let wide =
        ((fov - LOOK_DOWN_VIEW[0]) / (LOOK_DOWN_VIEW[1] - LOOK_DOWN_VIEW[0])).clamp(0.0, 1.0);
    let from = mix(LOOK_DOWN_FROM, wide);
    let along = ((down - from) / (mix(LOOK_DOWN_FULL, wide) - from)).clamp(0.0, 1.0);
    let base = if whole { BACK } else { BACK_LEGS };
    base + extra * mix(LOOK_DOWN_SHARE, wide) * along
}

/// How far the eye is drawn below the drawn eye (metres, 0 or less): the stair step still being eased out and the
/// landing dip. The body sinks by the same: after a landing on a tread the eye sits that far under where the feet put it,
/// and the knee and shoe would come up in front of it.
fn sink_of(player: &Gd<Object>, drawn: &Gd<Object>, camera: &Gd<Camera3D>, k: &Names) -> f64 {
    let motor =
        field::<Gd<Object>>(player, &k.controller).and_then(|c| field::<Gd<Object>>(&c, &k.motor));
    let eye = match motor {
        Some(motor) => crate::script_answers::eye(&motor, drawn).map(|at| f64::from(at.y)),
        None => eye_height(player, k)
            .zip(field::<Vector3>(drawn, &k.position))
            .map(|(height, at)| f64::from(at.y) + height),
    };
    let offset = field::<Vector3>(player, &k.camera_offset).unwrap_or(Vector3::ZERO);
    eye.map_or(0.0, |eye| {
        (f64::from(camera.get_global_position().y) - f64::from(offset.y) - eye).min(0.0)
    })
}

/// Turns `player`'s body to `yaw` degrees plus the wall run's own turn and lean. `batched` queues the turn for
/// [`GSSimFcOwnView::apply_queued`] while the frame's batch is open.
pub(crate) fn pose_body(
    this: &mut Gd<GSSimFcOwnView>,
    player: &Gd<Object>,
    drawn: &Gd<Object>,
    yaw: f64,
    delta: f64,
    batched: bool,
) {
    let k = names_of(this);
    let Some(mut mesh) = field::<Gd<Node3D>>(player, &k.body_mesh) else {
        return;
    };
    let motion = field::<Gd<Object>>(player, &k.body_motion).or_else(|| motion(player, &k));
    let Some(motion) = motion else {
        return;
    };
    let Some(mut eased) = field::<Gd<GSSimFpsViewMotion>>(&motion, &k.native) else {
        return;
    };
    let Some(block) = field::<PackedFloat64Array>(drawn, &k._f) else {
        return;
    };
    let mut f = block.to_vec();
    let Some(row) = DrawnRow::read_any(&f, 0.0) else {
        return;
    };
    let on_wall = f[WALL_RUN_TIME] >= 0.0;
    // The wall is not replicated: a body drawn from the wire finds it with two rays, once a run. Kept past the run, the
    // next one along a wall on the other side would lean into the air.
    let was = vec3(&f, WALL_NORMAL);
    let wall = if !on_wall {
        Vector3::ZERO
    } else if was == Vector3::ZERO && mesh.is_inside_tree() {
        let mask = field::<Gd<Object>>(player, &k.controller)
            .and_then(|c| field::<Gd<Object>>(&c, &k.tunables))
            .and_then(|t| field::<i64>(&t, &k.collision_mask))
            .unwrap_or(1);
        let space = mesh.get_world_3d().and_then(|w| w.get_direct_space_state());
        let velocity = Vector3::new(row.velocity[0], row.velocity[1], row.velocity[2]);
        wall_probe::find(
            space,
            vec3(&f, 0),
            velocity,
            mask as u32,
            WALL_REACH,
            WALL_CHEST,
        )
    } else {
        was
    };
    if wall != was {
        put(&mut drawn.clone(), &k.wall_normal, wall);
        for (slot, value) in f[WALL_NORMAL..].iter_mut().zip([wall.x, wall.y, wall.z]) {
            *slot = f64::from(value);
        }
    }
    let (turn, roll) = {
        let mut eased = eased.bind_mut();
        // Off a wall with the lean eased out, the advance only moves cues a body never reads.
        if on_wall
            || eased.motion.body_yaw.abs() > POSE_SETTLED_DEG
            || eased.motion.body_roll.abs() > POSE_SETTLED_DEG
        {
            eased.ease(&motion, &f, delta);
        }
        (
            yaw + f64::from(eased.motion.body_yaw),
            f64::from(eased.motion.body_roll),
        )
    };
    if batched {
        this.bind_mut().queue.push(Turned {
            mesh,
            yaw: turn,
            roll,
        });
        return;
    }
    turn_mesh(&mut mesh, turn, roll, yes(player, &k.pose_skip_enabled));
}

/// A body that did not turn keeps its placement: a write re-propagates the transform through the whole figure even when
/// it is the same. Compared against the node itself, so whatever else turned it is undone.
fn turn_mesh(mesh: &mut Gd<Node3D>, yaw: f64, roll: f64, skip: bool) {
    let rows = pose_basis(yaw, roll);
    if skip && basis_equal_approx(&rows_of(&mesh.get_global_basis()), &rows) {
        return;
    }
    mesh.set_global_basis(basis_of(&rows));
}

static PROBE: Stock = Stock::new("gs_camera_probe.gd", &["resolve", "reset"]);
static FIGURE: Stock = Stock::new("fc_player_figure.gd", &["_make_third_person_probe"]);
static BUILD: Stock = Stock::new("fc_player_build.gd", &["_make_body_motion", "eye_height"]);

fn eye_height(player: &Gd<Object>, k: &Names) -> Option<f64> {
    #[cfg(feature = "motor")]
    if BUILD.extends(player) && BUILD.own(player) & 2 == 0 {
        return Some(crate::fc_tick::who::eye_height());
    }
    ask(player, &k.eye_height, &[])
}

fn probe_for(player: &Gd<Object>, camera: &Gd<Camera3D>, k: &Names) -> Option<Gd<Object>> {
    if !FIGURE.extends(player) || FIGURE.own(player) != 0 {
        return ask(player, &k._make_third_person_probe, &[]);
    }
    let mut class = try_load::<Script>("res://addons/gs_core/camera/gs_camera_probe.gd").ok()?;
    let mask = field::<i64>(player, &k.third_person_mask).unwrap_or(1);
    let probe = class
        .call("new", vslice![camera.get_world_3d(), mask])
        .try_to::<Gd<Object>>()
        .ok()?;
    player.clone().set(&k._tp_probe, &probe.to_variant());
    Some(probe)
}

fn motion(player: &Gd<Object>, k: &Names) -> Option<Gd<Object>> {
    if !BUILD.extends(player) || BUILD.own(player) & 1 != 0 {
        return ask(player, &k._make_body_motion, &[]);
    }
    let mut class =
        try_load::<Script>("res://addons/gs_player_controller/fp/nodes/gs_fps_view_motion.gd")
            .ok()?;
    let mut motion = class.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    let mut body = player.clone();
    body.set(&k.body_motion, &motion.to_variant());
    let rules = crate::fc_tick::global("res://game/fc_player_tunables.gd")
        .and_then(|script| script.try_cast::<Script>().ok())
        .and_then(|script| script.get_script_constant_map().get("BODY_RULES"))
        .and_then(|value| value.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    for key in ["wall_run_body_roll", "wall_run_body_yaw"] {
        if let Some(value) = rules.get(key) {
            motion.set(key, &value);
        }
    }
    if player.get("_row_armed").booleanize() {
        drop_row(&mut body);
    }
    if let Ok(rules) = player.get("_body_rules").try_to::<VarDictionary>() {
        for (key, value) in rules.iter_shared() {
            if let Ok(name) = key.try_to_relaxed::<StringName>() {
                motion.set(&name, &value);
            }
        }
    }
    Some(motion)
}

fn drop_row(body: &mut Gd<Object>) {
    static ROW: Stock = Stock::new("fc_player_rest_batch.gd", &["_row_drop"]);
    if !ROW.extends(body) || ROW.own(body) != 0 {
        body.call("_row_drop", &[]);
        return;
    }
    body.set("_row_armed", &false.to_variant());
    let Ok(mut render) = body
        .get("_render")
        .try_to::<Gd<crate::remote_render::GSSimRemoteRender>>()
    else {
        return;
    };
    if body.get("_clip_armed").booleanize() {
        render.bind_mut().crowd_clip_take_back(body.clone());
    }
    let min = render.bind_mut().crowd_drop(body.instance_id().to_i64());
    if !min.is_nan() {
        body.set("_anim_min_dt", &min.to_variant());
    }
}

/// Moves the camera from the eye to behind it, swept so that a wall it swings toward pulls it in, and draws the body on
/// the drawn feet: the player's node is moved by the tick, and a body drawn at the tick under a camera drawn per frame
/// shakes.
#[allow(clippy::too_many_arguments)]
fn third_person(
    this: &mut Gd<GSSimFcOwnView>,
    player: &Gd<Object>,
    drawn: &Gd<Object>,
    camera: &mut Gd<Camera3D>,
    pivot: Vector3,
    f: &[f64],
    delta: f64,
    k: &Names,
) {
    let probe = field::<Gd<Object>>(player, &k._tp_probe).or_else(|| probe_for(player, camera, k));
    if let Some(mut probe) = probe {
        let mask = field::<i64>(player, &k.third_person_mask).unwrap_or(1);
        put(&mut probe, &k.collision_mask, mask);
        let wanted = pivot + camera.get_global_basis() * THIRD_PERSON_OFFSET;
        let args = [pivot.to_variant(), wanted.to_variant(), delta.to_variant()];
        if PROBE.extends(&probe)
            && PROBE.own(&probe) & 1 == 0
            && let Ok(mut native) = probe.get("_native").try_to::<Gd<GSSimCameraProbe>>()
            && let Ok(value) = probe.clone().try_cast::<RefCounted>()
        {
            camera.set_global_position(native.bind_mut().resolve(value, pivot, wanted, delta));
        } else if let Some(at) = ask::<Vector3>(&probe, &k.resolve, &args) {
            camera.set_global_position(at);
        }
    }
    if let Some(mut body) = field::<Gd<Node3D>>(player, &k.body_mesh) {
        body.set_global_position(vec3(f, 0));
        pose_body(this, player, drawn, f[YAW], delta, false);
    }
}

/// In first person: places the player's own body, when one is drawn, at the drawn feet behind the eye.
fn own_body(
    this: &mut Gd<GSSimFcOwnView>,
    player: &Gd<Object>,
    drawn: &Gd<Object>,
    camera: &Gd<Camera3D>,
    f: &[f64],
    delta: f64,
    k: &Names,
) {
    if let Some(probe) = field::<Gd<Object>>(player, &k._tp_probe) {
        if PROBE.extends(&probe)
            && PROBE.own(&probe) & 2 == 0
            && let Ok(mut native) = probe.get("_native").try_to::<Gd<GSSimCameraProbe>>()
        {
            native.bind_mut().reset();
        } else {
            probe.clone().call(&k.reset, &[]);
        }
    }
    let mode = field::<i64>(player, &k.own_body_mode).unwrap_or(0);
    if mode <= 0 {
        return;
    }
    let Some(mut body) = field::<Gd<Node3D>>(player, &k.body_mesh).filter(|b| b.is_visible())
    else {
        return;
    };
    pose_body(this, player, drawn, f[YAW], delta, false);
    let grounded = DrawnRow::read_any(f, 0.0).is_some_and(|row| row.on_ground());
    let mut back = back_of(player, real(drawn, &k.pitch), k);
    if !grounded {
        back += AIRBORNE_BACK;
    }
    let sink = sink_of(player, drawn, camera, k) as f32;
    body.set_global_position(vec3(f, 0) + yawed(f[YAW]) * Vector3::new(0.0, sink, back as f32));
}

/// Whether the gun in hand is being reloaded and is one whose reload hides the body (`reload_hides_body`).
fn reload_hides(player: &Gd<Object>, k: &Names) -> bool {
    let Some(arsenal) = field::<Gd<Object>>(player, &k.arsenal) else {
        return false;
    };
    if !crate::held_slot::is_reloading(&arsenal) {
        return false;
    }
    let hiding: Option<Array<StringName>> = field(player, &k.reload_hides_body);
    let id = crate::held_slot::current_def(&arsenal)
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|def| field::<StringName>(&def, &k.id));
    hiding
        .zip(id)
        .is_some_and(|(hiding, id)| hiding.contains(&id))
}

/// The drawn body, built on the first ask.
fn body_of(player: &Gd<Object>, k: &Names) -> Option<Gd<Node3D>> {
    let body = field::<Gd<Node3D>>(player, &k.body_mesh);
    if body.is_some() {
        return body;
    }
    let args = [Color::WHITE.to_variant(), player.get(&k.avatar)];
    player.clone().call(&k.attach_body_mesh, &args);
    field(player, &k.body_mesh)
}

fn first_person(player: &Gd<Object>, k: &Names) -> Option<Gd<Object>> {
    #[cfg(feature = "ragdoll")]
    {
        static PLAYER: crate::stock::Stock =
            crate::stock::Stock::new("fc_player_body.gd", &["_make_first_person"]);
        if PLAYER.extends(player) && PLAYER.own(player) == 0 {
            let mut script = try_load::<godot::classes::Script>(
                "res://addons/gs_player_char/nodes/gs_player_first_person_body.gd",
            )
            .ok()?;
            let mut made = script.call("new", &[]).try_to::<Gd<Object>>().ok()?;
            made.set("back_offset", &0.0.to_variant());
            let mut names = PackedStringArray::new();
            for name in ["leg", "foot", "shoe", "boot"] {
                names.push(&GString::from(name));
            }
            made.set("shown_names", &names.to_variant());
            player.clone().set(&k._first_person, &made.to_variant());
            return Some(made);
        }
    }
    ask(player, &k._make_first_person, &[])
}

/// Makes a box avatar's cut body whole again.
fn restore(player: &Gd<Object>, k: &Names) {
    if let Some(mut cut) = field::<Gd<Object>>(player, &k._first_person) {
        #[cfg(feature = "ragdoll")]
        crate::ragdoll::break_body::first_person::restore(&mut cut);
        #[cfg(not(feature = "ragdoll"))]
        cut.call(&k.restore, &[]);
    }
}

fn show(node: Option<Gd<Node3D>>, shown: bool) {
    if let Some(mut node) = node {
        node.set_visible(shown);
    }
}

/// Seen from behind: the whole body and the gun in its hands. [`own_body`]'s place is given by the view.
fn show_whole(player: &Gd<Object>, k: &Names) {
    let Some(mut body) = body_of(player, k) else {
        return;
    };
    restore(player, k);
    if let Some(mut figure) = field::<Gd<Object>>(player, &k.figure) {
        put(&mut figure, &k.first_person, VIEW_WHOLE);
        put(&mut figure, &k.position, Vector3::ZERO);
    }
    body.set_visible(true);
    let side =
        field::<Gd<GSSimFcHeld>>(player, &k._held_side).or_else(|| ask(player, &k.held_side, &[]));
    if let Some(side) = side {
        held::present(&side, player.clone(), false);
    }
}

#[godot_api]
impl GSSimFcOwnView {
    #[func]
    fn make_body_motion(player: Gd<Object>) -> Option<Gd<Object>> {
        let _entered = crate::stock::entered(&player, "_make_body_motion");
        motion(&player, &Names::new())
    }

    #[func]
    fn make_probe(player: Gd<Object>, camera: Gd<Camera3D>) -> Option<Gd<Object>> {
        let _entered = crate::stock::entered(&player, "_make_third_person_probe");
        probe_for(&player, &camera, &Names::new())
    }

    /// Shows [param player]'s own body as [param mode] says (GSPlayerViewRules' off, legs or full), or hides it: in
    /// third person or a vehicle's chase view whole with its gun; in first person never while dead, on a wall run (the legs against the wall fill
    /// the view over the gun) or in a reload that brings the tube past the chest. Placed by [method aim].
    #[func(gd_self)]
    pub(crate) fn show_body(this: Gd<Self>, player: Gd<Object>, mode: i64) {
        crate::calls::hit("GSSimFcOwnView.show_body");
        let k = names_of(&mut { this });
        let camera = field::<Gd<Camera3D>>(&player, &k.camera).filter(|c| c.is_current());
        let alive = crate::fc_tick::who::living(&mut player.clone());
        if alive
            && camera.is_some()
            && (yes(&player, &k.third_person) || yes(&player, &k.chase_view))
        {
            show_whole(&player, &k);
            return;
        }
        let on_wall = || {
            field::<Gd<Object>>(&player, &k.controller)
                .and_then(|c| field::<Gd<Object>>(&c, &k.state))
                .and_then(|state| field::<PackedFloat64Array>(&state, &k._f))
                .and_then(|f| f.get(WALL_RUN_TIME))
                .is_some_and(|time| time >= 0.0)
        };
        let drawn = camera.filter(|_| {
            mode > 0 && alive && !yes(&player, &k._fell) && !on_wall() && !reload_hides(&player, &k)
        });
        let Some(mut camera) = drawn else {
            restore(&player, &k);
            if let Some(mut figure) = field::<Gd<Object>>(&player, &k.figure) {
                put(&mut figure, &k.first_person, VIEW_WHOLE);
            }
            show(field(&player, &k.body_mesh), false);
            show(field(&player, &k.held), false);
            return;
        };
        let Some(mut body) = body_of(&player, &k) else {
            return;
        };
        show(field(&player, &k.held), false);
        body.set_visible(true);
        if let Some(mut figure) = field::<Gd<Object>>(&player, &k.figure) {
            let view = if mode >= 2 { VIEW_BODY } else { VIEW_LEGS };
            put(&mut figure, &k.first_person, view);
            // The shadow-only copy (head included) goes on its own layer, once a figure.
            if field::<Gd<Object>>(&player, &k._own_shadow_figure).as_ref() != Some(&figure) {
                put(&mut player.clone(), &k._own_shadow_figure, figure.clone());
                put(&mut figure, &k.own_shadow_layers, i64::from(OWN_SHADOW_BIT));
            }
            // The eye never draws that layer: the copy still reached the colour pass as a dark cut-out of the arms
            // beside the gun. The lights cast it.
            let seen = camera.get_cull_mask();
            if seen & OWN_SHADOW_BIT != 0 {
                camera.set_cull_mask(seen & !OWN_SHADOW_BIT);
            }
            return;
        }
        let cut =
            field::<Gd<Object>>(&player, &k._first_person).or_else(|| first_person(&player, &k));
        if let Some(mut cut) = cut {
            #[cfg(feature = "ragdoll")]
            crate::ragdoll::break_body::first_person::apply(&mut cut, body);
            #[cfg(not(feature = "ragdoll"))]
            cut.call(&k.apply, &[body.to_variant()]);
        }
    }

    /// Places [param player]'s camera for this frame on [param drawn]: the recoil punch, the landing dip, roll and
    /// widening, then third person or the own body, and the field of view.
    #[func(gd_self)]
    pub(crate) fn aim(this: Gd<Self>, player: Gd<Object>, drawn: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcOwnView.aim");
        let mut this = this;
        let k = names_of(&mut this);
        let (Some(mut camera), Some(view)) = (
            field::<Gd<Camera3D>>(&player, &k.camera),
            field::<Gd<Node3D>>(&player, &k.view),
        ) else {
            return;
        };
        let Some(block) = field::<PackedFloat64Array>(&drawn, &k._f).filter(|b| b.len() > YAW)
        else {
            return;
        };
        let f = block.as_slice();
        #[cfg(feature = "motor")]
        let alive = crate::fc_tick::who::living(&mut player.clone());
        #[cfg(not(feature = "motor"))]
        let alive: bool = ask(&player, &k.is_alive, &[]).unwrap_or(false);
        let punch = field::<Gd<Object>>(&player, &k.recoil_view)
            .map_or(Vector2::ZERO, |r| super::recoil::step(&r, delta, alive));

        // The landing dip, the roll and the widening, once a frame from the drawn state.
        let (mut dip, mut nod, mut lean, mut widen) = (0.0, 0.0, 0.0, 0.0);
        let mut shift = Vector3::ZERO;
        if let Some(motion) = field::<Gd<Object>>(&player, &k.camera_motion)
            && let Some(mut eased) = field::<Gd<GSSimFpsViewMotion>>(&motion, &k.native)
        {
            let mut eased = eased.bind_mut();
            eased.ease(&motion, f, delta);
            let now = &eased.motion;
            dip = now.dip;
            nod = f64::from(now.pitch(&eased.tuning));
            lean = f64::from(now.roll(eased.tuning.roll_limit));
            widen = f64::from(now.fov);
            shift = Vector3::new(now.eye_shift[0], now.eye_shift[1], now.eye_shift[2]);
        }
        let pivot = view.get_global_position();
        let offset = field::<Vector3>(&player, &k.camera_offset).unwrap_or(Vector3::ZERO);
        let breath = field::<Vector2>(&player, &k._scope_breath).unwrap_or(Vector2::ZERO);
        camera.set_global_position(pivot + offset + Vector3::new(0.0, dip, 0.0) + shift);
        camera.set_global_rotation(Vector3::new(
            pitch_of(
                real(&drawn, &k.pitch),
                f64::from(punch.x) + nod + f64::from(breath.y),
            ) as f32,
            deg_to_rad(f[YAW] + f64::from(punch.y) + f64::from(breath.x)) as f32,
            roll_of(real(&player, &k.camera_roll), lean) as f32,
        ));
        if yes(&player, &k.third_person) && camera.is_current() {
            third_person(&mut this, &player, &drawn, &mut camera, pivot, f, delta, &k);
        } else {
            own_body(&mut this, &player, &drawn, &camera, f, delta, &k);
        }
        // Widened from the player's own field of view, then zoomed by the aim: a scope at a run is the scope's zoom of
        // a slightly wider lens, and nothing compounds frame to frame.
        let fov = (real(&player, &k._base_fov) + widen) * real(&player, &k._view_fov_scale);
        camera.set_fov(fov as f32);
    }

    /// Turns every queued body, before the frame's guns and tags are placed on them.
    pub(crate) fn apply_queued(&mut self, skip: bool) {
        for mut turned in self.queue.drain(..) {
            if turned.mesh.is_instance_valid() {
                turn_mesh(&mut turned.mesh, turned.yaw, turned.roll, skip);
            }
        }
    }

    /// Metres [param player]'s own body stands behind the eye at a view [param pitch] in degrees (negative is down).
    #[func(gd_self)]
    fn body_back(this: Gd<Self>, player: Gd<Object>, pitch: f64) -> f64 {
        crate::calls::hit("GSSimFcOwnView.body_back");
        let k = names_of(&mut { this });
        back_of(&player, pitch, &k)
    }

    /// The camera's roll in radians: [param effects] (shake and flinch, radians) plus [param motion_deg], bounded.
    #[func]
    fn view_roll(&self, effects: f64, motion_deg: f64) -> f64 {
        crate::calls::hit("GSSimFcOwnView.view_roll");
        roll_of(effects, motion_deg)
    }

    /// The camera's pitch in radians: the look [param pitch_deg] plus [param effects_deg], held short of the poles.
    #[func]
    fn view_pitch(&self, pitch_deg: f64, effects_deg: f64) -> f64 {
        crate::calls::hit("GSSimFcOwnView.view_pitch");
        pitch_of(pitch_deg, effects_deg)
    }
}
