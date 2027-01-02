//! The FPS motor's 19 tick values, 65 move values and per-state input.
//! The motor keeps both rows until the tunable revision or the speed scale changes.
use crate::fps_glue::GSSimFpsSettle;
use crate::motor_state::GSSimMotorState;
use crate::roster_tick::{consts_of, vec3};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;

static TUN: Stock = Stock::new(
    "gs_fps_tunables.gd",
    &[
        "speed_for",
        "jump_velocity",
        "max_slope_radians",
        "height_at",
    ],
);
static MOTOR: Stock = Stock::new("gs_fps_motor.gd", &["_height"]);

pub(crate) fn value(t: &Obj, name: &str) -> f64 {
    let v = t.get(name);
    match v.get_type() {
        VariantType::BOOL => i64::from(v.booleanize()) as f64,
        VariantType::INT => v.to::<i64>() as f64,
        _ => v.to::<f64>(),
    }
}

fn bit(t: &Obj, name: &str) -> f64 {
    i64::from(t.get(name).booleanize()) as f64
}

pub(crate) fn jump(t: &Obj) -> f64 {
    if TUN.own(t) & 2 != 0 {
        return t.clone().call("jump_velocity", &[]).to();
    }
    (2.0 * value(t, "gravity") * value(t, "jump_height")).sqrt()
}

pub(crate) fn slope(t: &Obj) -> f64 {
    if TUN.own(t) & 4 != 0 {
        return t.clone().call("max_slope_radians", &[]).to();
    }
    value(t, "max_slope_angle").to_radians()
}

pub(crate) fn speed(t: &Obj, buttons: i64, load: f64, top: f64) -> f64 {
    if TUN.own(t) & 1 != 0 {
        return t
            .clone()
            .call("speed_for", vslice![buttons, load, top])
            .to();
    }
    let on = |name: &str| t.get(name).booleanize();
    let mut sprinting = false;
    let mut scale = if on("can_crouch") && buttons & 2 != 0 {
        value(t, "crouch_speed_scale")
    } else if on("can_walk") && buttons & 8 != 0 {
        value(t, "walk_speed_scale")
    } else if on("can_sprint") && buttons & 4 != 0 {
        sprinting = true;
        1.0 + (value(t, "sprint_speed_scale") - 1.0)
            * (1.0 - (load * value(t, "sprint_load_speed")).clamp(0.0, 1.0))
    } else {
        1.0
    };
    let aim = t.get("aim_button").to::<i64>();
    if aim > 0 && buttons & aim != 0 && !(sprinting && on("sprint_blocks_aim")) {
        scale *= value(t, "aim_speed_scale");
    }
    let wish = value(t, "max_speed") * top * scale;
    let limit = value(t, "max_wish_speed");
    (if limit > 0.0 { wish.min(limit) } else { wish }) * value(t, "speed_scale")
}

pub(crate) fn height(motor: &Obj, state: &Obj) -> f64 {
    if MOTOR.own(motor) & 1 != 0 {
        return motor.clone().call("_height", &[state.to_variant()]).to();
    }
    let t = motor.get("tunables").to::<Obj>();
    let crouch = crate::fps_state::value::<f64>(state, "crouch_fraction");
    if TUN.own(&t) & 8 != 0 {
        return t.clone().call("height_at", &[crouch.to_variant()]).to();
    }
    let stand = value(&t, "stand_height");
    stand + (value(&t, "crouch_height") - stand) * crouch.clamp(0.0, 1.0)
}

fn head(t: &Obj, scale: f64) -> PackedFloat64Array {
    PackedFloat64Array::from(vec![
        value(t, "max_slide_iterations"),
        value(t, "crease_slide"),
        value(t, "skin_width"),
        value(t, "max_slide_planes"),
        value(t, "step_height"),
        value(t, "radius"),
        slope(t),
        jump(t),
        value(t, "ground_snap"),
        value(t, "ground_snap_distance"),
        value(t, "crest_launch_speed_scale"),
        value(t, "max_speed") * scale,
        value(t, "stop_speed"),
        value(t, "air_friction"),
        value(t, "max_velocity"),
        value(t, "backward_speed_scale"),
        value(t, "max_air_wish_speed"),
        value(t, "wall_slide_speed"),
        value(t, "wall_run_vertical_damping"),
    ])
}

fn tail(t: &Obj) -> [f64; 65] {
    [
        value(t, "can_jump"),
        value(t, "auto_hop"),
        value(t, "jump_buffer_time"),
        value(t, "jump_cooldown"),
        value(t, "coyote_time"),
        value(t, "bhop_speed_cap_scale"),
        value(t, "jump_adds_to_velocity"),
        value(t, "launch_enabled"),
        value(t, "launch_button"),
        value(t, "launch_from_air"),
        value(t, "launch_velocity"),
        value(t, "launch_forward"),
        value(t, "launch_cooldown"),
        value(t, "dash_enabled"),
        value(t, "dash_button"),
        value(t, "dash_from_air"),
        value(t, "dash_speed"),
        value(t, "dash_cooldown"),
        value(t, "dash_lift"),
        value(t, "slide_enabled"),
        value(t, "slide_duration"),
        value(t, "slide_end_speed"),
        value(t, "can_crouch"),
        value(t, "slide_requires_sprint"),
        value(t, "slide_min_speed"),
        value(t, "slide_boost"),
        value(t, "slide_max_speed"),
        value(t, "slide_cooldown"),
        value(t, "friction"),
        value(t, "slide_friction"),
        value(t, "accelerate"),
        value(t, "slide_accelerate"),
        value(t, "wall_run_enabled"),
        value(t, "wall_jump_enabled"),
        value(t, "wall_run_auto"),
        value(t, "wall_run_on_jump"),
        value(t, "wall_run_jump_min_speed"),
        value(t, "wall_run_min_speed"),
        value(t, "wall_max_angle_from_vertical"),
        value(t, "wall_reach"),
        value(t, "wall_run_max_time"),
        value(t, "wall_run_end_speed"),
        (bit(t, "wall_run_requires_forward") + 2.0 * bit(t, "wall_run_requires_sprint")),
        value(t, "wall_run_max_fall_speed"),
        value(t, "wall_run_max_approach_angle"),
        value(t, "wall_run_min_height"),
        value(t, "wall_run_min_length"),
        value(t, "wall_run_cooldown"),
        value(t, "wall_run_jump_max_angle"),
        value(t, "wall_run_turn_view"),
        value(t, "wall_run_turn_view_max_angle"),
        value(t, "wall_jump_max_per_wall"),
        value(t, "wall_jump_max_per_air"),
        value(t, "wall_jump_look_blend"),
        value(t, "wall_jump_push_speed"),
        value(t, "wall_jump_up_speed"),
        value(t, "can_crouch"),
        value(t, "stand_height"),
        value(t, "crouch_height"),
        value(t, "crouch_transition_time"),
        value(t, "instant_air_crouch"),
        value(t, "radius"),
        value(t, "edge_friction"),
        value(t, "edge_friction_reach"),
        value(t, "edge_friction_drop"),
    ]
}

pub(crate) fn tick(motor: &mut Obj) -> PackedFloat64Array {
    let t = motor.get("tunables").to::<Obj>();
    let rev = t.get("revision");
    let scale = motor.get("max_speed_scale");
    if motor.get("_tun_for") == t.to_variant()
        && motor.get("_tun_rev") == rev
        && motor.get("_tun_scale") == scale
    {
        return motor.get("_tun_cache").to();
    }
    let row = head(&t, scale.to());
    motor.set("_tun_cache", &row.to_variant());
    motor.set("_tun_full_cache", &PackedFloat64Array::new().to_variant());
    motor.set("_tun_for", &t.to_variant());
    motor.set("_tun_rev", &rev);
    motor.set("_tun_scale", &scale);
    row
}

pub(crate) fn full(motor: &mut Obj, mut row: PackedFloat64Array) -> PackedFloat64Array {
    let cached = motor.get("_tun_full_cache").to::<PackedFloat64Array>();
    if !cached.is_empty() {
        return cached;
    }
    let t = motor.get("tunables").to::<Obj>();
    row.extend(tail(&t));
    motor.set("_tun_full_cache", &row.to_variant());
    row
}

fn kept(m: &Obj) -> Option<Gd<GSSimMotorState>> {
    m.get("_mstate").try_to().ok()
}

fn unmoved(m: &Obj) -> bool {
    let node = m.get("_rest_ground_node");
    if node.is_nil() {
        return true;
    }
    node.try_to::<Gd<Node3D>>().is_ok_and(|ground| {
        ground.is_inside_tree()
            && ground.get_global_transform() == m.get("_rest_ground_xform").to::<Transform3D>()
    })
}

fn pull(m: &mut Obj) {
    let Some(stamp) = kept(m) else {
        return;
    };
    let row = stamp.bind().rest();
    let r = row.as_slice();
    m.set("_rest_in_script", &true.to_variant());
    m.set("_rest_position", &vec3(r, 1).to_variant());
    m.set("_rest_velocity", &vec3(r, 4).to_variant());
    m.set("_rest_normal", &vec3(r, 7).to_variant());
    m.set(
        "_rest_ground_id",
        &((r[10] as i64) | (r[11] as i64) << 32).to_variant(),
    );
    m.set("_rest_height", &r[12].to_variant());
}

pub(crate) fn rest_bits(m: &mut Obj, state: &Obj) -> i64 {
    let reuse = if m.get("reuse_settled_ground").booleanize() {
        2
    } else {
        0
    };
    if !m.get("_rest_valid").booleanize()
        || state.get("surface") != m.get("_rest_surface")
        || !unmoved(m)
    {
        return reuse;
    }
    if !m.get("_rest_native").booleanize() {
        let Some(mut stamp) = kept(m) else {
            return reuse;
        };
        let pos = m.get("_rest_position").to::<Vector3>();
        let v = m.get("_rest_velocity").to::<Vector3>();
        let n = m.get("_rest_normal").to::<Vector3>();
        let id = m.get("_rest_ground_id").to::<i64>();
        let row = PackedFloat64Array::from([
            1.0,
            pos.x as f64,
            pos.y as f64,
            pos.z as f64,
            v.x as f64,
            v.y as f64,
            v.z as f64,
            n.x as f64,
            n.y as f64,
            n.z as f64,
            (id & 0xffffffff) as f64,
            (id >> 32) as f64,
            value(m, "_rest_height"),
        ]);
        stamp.bind_mut().set_rest(row);
        m.set("_rest_native", &true.to_variant());
    }
    reuse | 1
}

fn rest_ok(m: &mut Obj, state: &Obj, height: f64) -> bool {
    if !m.get("_rest_valid").booleanize() {
        return false;
    }
    if !m.get("_rest_in_script").booleanize() {
        pull(m);
    }
    crate::fps_state::get(state, "mode").to::<i64>() == 0
        && crate::fps_state::get(state, "velocity") == m.get("_rest_velocity")
        && crate::fps_state::get(state, "ground_normal") == m.get("_rest_normal")
        && state.get("ground_id") == m.get("_rest_ground_id")
        && state.get("surface") == m.get("_rest_surface")
        && height == value(m, "_rest_height")
        && unmoved(m)
}

fn effects(m: &mut Obj, t: &Obj) -> PackedFloat64Array {
    let clean = m.get("_effects_clean").booleanize();
    if clean {
        let row = m.get("_fill_clean").to::<PackedFloat64Array>();
        if row.len() == 9 {
            return row;
        }
    }
    let e = m.get("_effects").to::<Obj>();
    let flags = bit(&e, "deny_move") + 2.0 * bit(&e, "deny_jump") + 4.0 * bit(&e, "deny_crouch");
    let gravity = value(t, "gravity");
    let row = PackedFloat64Array::from([
        flags,
        value(&e, "jump"),
        jump(t),
        value(&e, "max_speed"),
        value(&e, "friction"),
        value(&e, "accelerate"),
        value(t, "air_accelerate") * value(&e, "air_accelerate"),
        gravity * value(&e, "gravity"),
        gravity * value(t, "wall_run_gravity_scale") * value(&e, "gravity"),
    ]);
    m.set(
        if clean { "_fill_clean" } else { "_fill_dirty" },
        &row.to_variant(),
    );
    row
}

pub(crate) fn extra(
    m: &mut Obj,
    state: &Obj,
    command: &Obj,
    delta: f64,
    bits: bool,
    out: &mut [f64],
) {
    let fill = bits && m.get("batch_fill").booleanize();
    let height = if fill { 0.0 } else { height(m, state) };
    let t = m.get("tunables").to::<Obj>();
    let rev = t.get("revision");
    if m.get("_fill_for") != t.to_variant() || m.get("_fill_rev") != rev {
        m.set("_fill_for", &t.to_variant());
        m.set("_fill_rev", &rev);
        m.set("_fill_buttons", &(-1i64).to_variant());
        m.set("_fill_clean", &PackedFloat64Array::new().to_variant());
    }
    let buttons = command.get("buttons").to::<i64>();
    let stance = if state.get("sprinting").booleanize() {
        buttons
    } else {
        buttons & !4
    };
    let scale = value(m, "max_speed_scale");
    let load = value(m, "load_fraction");
    let mut top = value(m, "_fill_speed");
    if stance != m.get("_fill_buttons").to::<i64>()
        || load != value(m, "_fill_load")
        || scale != value(m, "_fill_scale")
    {
        top = speed(&t, stance, load, scale);
        m.set("_fill_speed", &top.to_variant());
        m.set("_fill_buttons", &stance.to_variant());
        m.set("_fill_scale", &scale.to_variant());
        m.set("_fill_load", &load.to_variant());
    }
    out[0] = height;
    if bits {
        out[1] = (rest_bits(m, state) | if fill { 32 } else { 0 }) as f64;
    } else {
        out[1] = i64::from(rest_ok(m, state, height)) as f64;
        let pos = m.get("_rest_position").to::<Vector3>();
        out[2..5].copy_from_slice(&[pos.x as f64, pos.y as f64, pos.z as f64]);
    }
    let movement = command.get("move").to::<Vector2>();
    out[5..11].copy_from_slice(&[
        delta,
        buttons as f64,
        value(state, "previous_buttons"),
        movement.x as f64,
        movement.y as f64,
        crate::fps_state::value::<f64>(state, "yaw"),
    ]);
    let c = effects(m, &t);
    let surface = m.get("_surface").to::<Obj>();
    let push = surface.get("push").to::<Vector3>();
    let scales = [
        value(&surface, "jump_scale"),
        value(&surface, "max_speed_scale"),
        value(&surface, "friction_scale"),
        value(&surface, "accelerate_scale"),
    ];
    let vals = consts_of(c.as_slice(), top, push, scales);
    if bits
        && m.get("_consts_native").booleanize()
        && let Some(mut stamp) = kept(m)
    {
        if stamp.bind().consts == Some(vals) && m.get("_consts_surface") == surface.to_variant() {
            out[1] = (out[1] as i64 | 4) as f64;
            return;
        }
        m.set("_consts_c", &c.to_variant());
        m.set("_consts_speed", &top.to_variant());
        m.set("_consts_surface", &surface.to_variant());
        m.set("_consts_push", &push.to_variant());
        m.set(
            "_consts_scales",
            &PackedFloat64Array::from(scales).to_variant(),
        );
        stamp.bind_mut().set_consts(PackedFloat64Array::from(vals));
    }
    out[11..27].copy_from_slice(&vals);
}

pub(crate) fn input(m: &mut Obj, state: &Obj, command: &Obj, delta: f64, out: &mut [f64]) {
    let cols = state.get("_f").to::<PackedFloat64Array>();
    let c = cols.as_slice();
    out[..12].copy_from_slice(&c[..12]);
    extra(m, state, command, delta, false, &mut out[12..39]);
    out[39..52].copy_from_slice(&c[14..27]);
}

#[godot_api(secondary)]
impl GSSimFpsSettle {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn fill(
        &self,
        mut motor: Obj,
        state: Obj,
        command: Obj,
        delta: f64,
        row: Variant,
        offset: i64,
        bits: bool,
        whole: bool,
    ) {
        crate::calls::hit("GSSimFpsSettle.fill");
        let mut values = [0.0; 52];
        let (start, end) = if whole {
            input(&mut motor, &state, &command, delta, &mut values);
            (0, 52)
        } else {
            extra(
                &mut motor,
                &state,
                &command,
                delta,
                bits,
                &mut values[12..39],
            );
            (12, 39)
        };
        for (i, value) in values.iter().enumerate().take(end).skip(start) {
            if bits && (14..17).contains(&i) || i >= 23 && values[13] as i64 & 4 != 0 {
                continue;
            }
            row.call("set", vslice![offset + i as i64, *value]);
        }
    }

    #[func]
    fn rest_bits(&self, mut motor: Obj, state: Obj) -> i64 {
        crate::calls::hit("GSSimFpsSettle.rest_bits");
        rest_bits(&mut motor, &state)
    }

    #[func]
    fn pull_rest(&self, mut motor: Obj) {
        crate::calls::hit("GSSimFpsSettle.pull_rest");
        pull(&mut motor);
    }
}

#[godot_api(secondary)]
impl GSSimFpsSettle {
    #[func]
    fn tunables(&self, mut motor: Obj) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsSettle.tunables");
        tick(&mut motor)
    }

    #[func]
    fn full_tunables(&self, mut motor: Obj, row: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimFpsSettle.full_tunables");
        full(&mut motor, row)
    }
}
