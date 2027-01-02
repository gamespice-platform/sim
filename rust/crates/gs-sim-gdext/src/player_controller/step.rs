//! Stock motor execution for local, predicted, first, deferred and refilled ticks.
use super::{bodies, clocks::GSSimMotorClocks};
use crate::batch::GSSimMotorBatch;
use crate::fps_glue::GSSimFpsSettle;
use crate::fps_rows::{self, value};
use crate::motor_state::GSSimMotorState;
use crate::roster_tick::GSSimRosterTick;
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_motor::crouch;

type Obj = Gd<Object>;
static MOTOR: Stock = Stock::new(
    "gs_fps_motor.gd",
    &[
        "simulate",
        "batch_prepare",
        "batch_resume",
        "batch_refill",
        "batch_crouch_now",
        "_update_crouch",
        "_simulate_head",
        "_simulate_tail",
        "_update_noclip",
        "_simulate_noclip",
        "_expire_modifiers",
        "_rebuild_effects",
    ],
);
static STATE: Stock = Stock::new("gs_fps_state.gd", &["mark_dirty"]);
static SWIM: Stock = Stock::new(
    "gs_fps_swim_mode.gd",
    &["_native_tail", "_simulate", "_uses_crouch"],
);
static LADDER: Stock = Stock::new(
    "gs_fps_ladder_mode.gd",
    &["_native_tail", "_simulate", "_uses_crouch"],
);
static AIRDRIFT_LADDER: Stock = Stock::new(
    "airdrift_ladder_mode.gd",
    &["_native_tail", "_simulate", "_uses_crouch"],
);
static FC_LADDER: Stock = Stock::new(
    "fc_ladder_mode.gd",
    &["_native_tail", "_simulate", "_uses_crouch"],
);
static FC_GLIDE: Stock = Stock::new(
    "fc_parachute_mode.gd",
    &["_native_tail", "_simulate", "_uses_crouch"],
);

/// A move mode whose tail is written here; a class that overrides its hooks sends its own.
#[derive(Clone, Copy, PartialEq)]
enum Known {
    Swim,
    Ladder,
    /// Fatal Contact's: carries a climber over the lip, and times the jump off on the game's tick.
    GameLadder,
    Glide,
}
const DONE: i64 = 0;
const DEFER: i64 = 1;
const READY: i64 = 2;
const GROUND: i64 = 0;
const AIR: i64 = 1;
const NOCLIP: i64 = 2;
const NOCLIP_BUTTON: i64 = 16;
const ROW_CROUCH: i64 = 16;
const ROW_EVENTS: i64 = 8;

thread_local! {
    static CLOCKS:Gd<GSSimMotorClocks> = GSSimMotorClocks::new_gd();
    static SETTLE:Gd<GSSimFpsSettle> = GSSimFpsSettle::new_gd();
    static EFFECTS:Gd<GSSimRosterTick> = GSSimRosterTick::new_gd();
}

fn number(o: &Obj, key: &str) -> i64 {
    o.get(key).to()
}
fn on(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn set(o: &mut Obj, key: &str, val: impl ToGodot) {
    o.set(key, &val.to_variant());
}
fn inc(m: &mut Obj, key: &str) {
    let now = number(m, key);
    set(m, key, now + 1);
}

pub(crate) fn dirty(s: &mut Obj) {
    if on(s, "batch_dirty") {
        return;
    }
    if STATE.own(s) != 0 {
        s.call("mark_dirty", &[]);
        return;
    }
    set(s, "batch_dirty", true);
    if let Ok(mut sink) = s.get("batch_sink").try_to::<Gd<GSSimMotorBatch>>() {
        sink.bind_mut().slot_stale(number(s, "batch_sink_slot"));
    }
}

pub(crate) fn motor_state(m: &mut Obj) -> Option<Gd<GSSimMotorState>> {
    if let Ok(held) = m.get("_mstate").try_to() {
        return Some(held);
    }
    let kept = GSSimMotorState::new_gd();
    set(m, "_mstate", kept.clone());
    set(m, "_consts_native", true);
    Some(kept)
}

pub(crate) fn release(m: &mut Obj) {
    let slot = number(m, "batch_slot");
    if slot >= 0
        && let Ok(mut owner) = m.get("batch_slot_owner").try_to::<Gd<GSSimMotorBatch>>()
    {
        owner.bind_mut().slot_remove(slot);
    }
    if let Ok(mut state) = m.get("batch_slot_state").try_to::<Obj>() {
        state.set("batch_sink", &Variant::nil());
    }
    set(m, "batch_slot", -1i64);
    for key in [
        "batch_slot_owner",
        "batch_slot_body",
        "batch_slot_state",
        "batch_slot_tun_for",
    ] {
        m.set(key, &Variant::nil());
    }
}

fn profiled(m: &Obj) -> bool {
    on(m, "profile")
}

fn lap(m: &mut Obj, phase: usize) {
    if !profiled(m) {
        return;
    }
    let now = Time::singleton().get_ticks_usec() as i64;
    let mut phases = m.get("phase_us").to::<PackedInt64Array>();
    phases[phase] += now - number(m, "_lap_at");
    set(m, "phase_us", phases);
    set(m, "_lap_at", now);
}

fn crouch(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    if MOTOR.own(m) & 32 != 0 {
        m.call("_update_crouch", vslice![*s, *c, delta]);
        return;
    }
    let t = m.get("tunables").to::<Obj>();
    let e = m.get("_effects").to::<Obj>();
    let mut body = m.get("body").to::<Obj>();
    let tune = crouch::Tun {
        can_crouch: on(&t, "can_crouch"),
        stand: value(&t, "stand_height"),
        crouch: value(&t, "crouch_height"),
        time: value(&t, "crouch_transition_time"),
        instant_air: on(&t, "instant_air_crouch"),
        radius: value(&t, "radius"),
    };
    let pos = crate::fps_state::get(s, "position").to::<Vector3>();
    let out = crouch::update(
        &tune,
        crate::fps_state::value::<f64>(s, "crouch_fraction"),
        number(c, "buttons") & 2 != 0,
        on(&e, "deny_crouch"),
        crate::fps_state::value::<i64>(s, "mode") != GROUND,
        delta,
        Vec3::new(pos.x, pos.y, pos.z),
        |at, h, r| bodies::overlaps(&mut body, at, h, r),
    );
    set(s, "crouch_held", out.held);
    if let Some(p) = out.position {
        set(s, "position", Vector3::new(p.x, p.y, p.z));
    }
    set(s, "crouch_fraction", out.fraction);
}

fn switch_noclip(m: &mut Obj, s: &mut Obj, c: &Obj, t: &Obj, e: &Obj) {
    if MOTOR.own(m) & 256 != 0 {
        m.call("_update_noclip", vslice![*s, *c]);
        return;
    }
    let current = crate::fps_state::value::<i64>(s, "mode");
    let forced = on(e, "force_noclip");
    if !forced && !on(t, "can_noclip") && !on(e, "grant_noclip") {
        if current == NOCLIP {
            set(s, "mode", AIR);
        }
        return;
    }
    let toggled = number(c, "buttons") & !number(s, "previous_buttons") & NOCLIP_BUTTON != 0;
    if forced && current != NOCLIP || !forced && toggled {
        set(s, "mode", if current == NOCLIP { AIR } else { NOCLIP });
        set(s, "velocity", Vector3::ZERO);
    }
}

fn fly(m: &mut Obj, s: &mut Obj, c: &Obj, t: &Obj, e: &Obj, delta: f64) {
    if MOTOR.own(m) & 512 != 0 {
        m.call("_simulate_noclip", vslice![*s, *c, delta]);
        return;
    }
    let (sy, cy) = crate::fps_state::value::<f64>(s, "yaw")
        .to_radians()
        .sin_cos();
    let (sp, cp) = value(s, "pitch").to_radians().sin_cos();
    let right = Vector3::new(cy as f32, 0.0, -sy as f32);
    let forward = Vector3::new((-sy * cp) as f32, sp as f32, (-cy * cp) as f32);
    let motion = c.get("move").to::<Vector2>();
    let speed = value(t, "noclip_speed") as f32;
    let mut wish = right * motion.x + forward * motion.y;
    if wish.length_squared() > 1.0 {
        wish = wish.normalized();
    }
    wish *= speed;
    let buttons = number(c, "buttons");
    if buttons & 1 != 0 {
        wish.y += speed;
    }
    if buttons & 2 != 0 {
        wish.y -= speed;
    }
    if on(e, "deny_move") {
        wish = Vector3::ZERO;
    }
    let velocity = crate::fps_state::get(s, "velocity").to::<Vector3>().lerp(
        wish,
        (value(t, "noclip_accelerate") * delta).clamp(0.0, 1.0) as f32,
    );
    set(s, "velocity", velocity);
    let position = crate::fps_state::get(s, "position").to::<Vector3>() + velocity * delta as f32;
    set(s, "position", position);
    set(s, "crouch_fraction", 0.0);
}

fn mode(m: &Obj, id: i64) -> Option<Obj> {
    m.get("_modes")
        .to::<Dictionary<i64, Gd<RefCounted>>>()
        .get(id)
        .map(|v| v.upcast())
}

fn stock_mode(custom: &Obj) -> Option<Known> {
    let script = custom.get_script()?;
    let name = script.get_path().to_string();
    match name.rsplit('/').next()? {
        "gs_fps_swim_mode.gd" if SWIM.own(custom) == 0 => Some(Known::Swim),
        "gs_fps_ladder_mode.gd" if LADDER.own(custom) == 0 => Some(Known::Ladder),
        "airdrift_ladder_mode.gd" if AIRDRIFT_LADDER.own(custom) == 0 => Some(Known::Ladder),
        "fc_ladder_mode.gd" if FC_LADDER.own(custom) == 0 => Some(Known::GameLadder),
        "fc_parachute_mode.gd" if FC_GLIDE.own(custom) == 0 => Some(Known::Glide),
        _ => None,
    }
}

fn custom_tun(
    m: &mut Obj,
    s: &Obj,
    c: &Obj,
    custom: &mut Obj,
    stock: Option<Known>,
) -> Option<PackedFloat64Array> {
    let head = fps_rows::tick(m);
    let mut row = fps_rows::full(m, head);
    if row.len() != 84 {
        return None;
    }
    let Some(known) = stock else {
        let data = row.to_variant();
        if !custom
            .call("_native_tail", vslice![*s, *c, *m, data, 84i64])
            .booleanize()
        {
            return None;
        }
        return data.try_to().ok();
    };
    let id = value(custom, "mode_id");
    if known == Known::Glide {
        row.extend([
            3.0,
            id,
            value(custom, "descent_speed"),
            value(custom, "brake"),
            value(custom, "steer_speed"),
            value(custom, "steer_accel"),
            f64::from(u8::from(on(custom, "require_hold"))),
        ]);
        return Some(row);
    }
    let volumes = custom.get("volumes").to::<Array<Aabb>>();
    if known != Known::Swim {
        let game = known == Known::GameLadder;
        let t = m.get("tunables").to::<Obj>();
        let radius = value(&t, "radius");
        let height = fps_rows::height(m, s);
        row.extend([
            2.0,
            id,
            value(custom, "climb_speed"),
            value(custom, "jump_off_speed"),
            value(custom, "reach"),
            if game { 1.0 } else { value(custom, "dampen") },
            f64::from(u8::from(game)),
            radius,
            height,
            value(s, "pitch"),
            volumes.len() as f64,
        ]);
        if number(c, "buttons") & 1 != 0 {
            let volumes = crate::mode_switch::GSSimFpsVolumes::new_gd();
            let touching = volumes.bind().touching(
                custom.clone(),
                crate::fps_state::get(s, "position").to(),
                radius,
                height,
            );
            if touching.size != Vector3::ZERO {
                let now = if game {
                    custom.get("now")
                } else {
                    s.get("tick")
                };
                custom.set("_jumped_off_tick", &now);
            }
        }
    } else {
        row.extend([
            1.0,
            id,
            value(custom, "swim_speed"),
            value(custom, "accelerate"),
            value(custom, "waist"),
            value(custom, "float_depth"),
            value(custom, "exit_speed"),
            value(custom, "exit_reach"),
            value(custom, "idle_sink_speed"),
            value(custom, "friction"),
            value(s, "pitch"),
            volumes.len() as f64,
        ]);
    }
    for b in volumes.iter_shared() {
        row.extend(
            [
                b.position.x,
                b.position.y,
                b.position.z,
                b.size.x,
                b.size.y,
                b.size.z,
            ]
            .map(f64::from),
        );
    }
    Some(row)
}

fn full(m: &Obj, s: &Obj, c: &Obj, delta: f64, tun: PackedFloat64Array) -> bool {
    SETTLE.with(|driver| {
        driver
            .bind()
            .full_tick(m.clone(), s.clone(), c.clone(), delta, tun)
    })
}

pub(crate) fn effects(m: &mut Obj, s: &Obj) {
    let held = s.get("modifiers").to::<Array<Vector2i>>();
    if on(m, "perf_caches") && on(m, "_effects_clean") && held.is_empty() {
        return;
    }
    let hooks = MOTOR.own(m);
    if hooks & 3072 != 0 {
        // `_rebuild_effects` is still the script's; the expiry is only there when overridden.
        if hooks & 1024 != 0 {
            m.call("_expire_modifiers", &[s.to_variant()]);
        } else {
            expire(s, held);
        }
        m.call("_rebuild_effects", &[s.to_variant()]);
        return;
    }
    stock_effects(m, s);
}

fn expire(s: &Obj, mut held: Array<Vector2i>) {
    let tick = crate::fps_state::value::<i64>(s, "tick");
    for i in (0..held.len()).rev() {
        if held.at(i).y >= 0 && tick >= i64::from(held.at(i).y) {
            held.remove(i);
        }
    }
}

fn stock_effects(m: &mut Obj, s: &Obj) {
    EFFECTS.with(|driver| {
        let mut driver = driver.clone();
        let mut driver = driver.bind_mut();
        driver.fresh_row();
        if let Some(rebuilt) = driver.effects_at(m, s, 0) {
            driver.write_effects(m, s, rebuilt);
        }
    });
}

pub(crate) fn can_wait(m: &Obj, s: &Obj, c: &Obj, t: &Obj) -> bool {
    let id = crate::fps_state::value::<i64>(s, "mode");
    on(m, "perf_caches")
        && !profiled(m)
        && on(m, "_effects_clean")
        && !on(t, "stamina_enabled")
        && s.get("modifiers").to::<Array<Vector2i>>().is_empty()
        && (id == GROUND || id == AIR)
        && mode(m, id).is_none()
        && !(on(t, "can_noclip")
            && number(c, "buttons") & !number(s, "previous_buttons") & NOCLIP_BUTTON != 0)
}

fn head(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64, batch: bool, wait: bool) -> bool {
    if MOTOR.own(m) & 64 != 0 {
        return m
            .call("_simulate_head", vslice![*s, *c, delta])
            .booleanize();
    }
    if profiled(m) {
        set(m, "_lap_at", Time::singleton().get_ticks_usec() as i64);
    }
    set(m, "view_turn", 0.0);
    inc(m, "ticks_simulated");
    let t = m.get("tunables").to::<Obj>();
    let e = m.get("_effects").to::<Obj>();
    let grounded = CLOCKS.with(|clock| {
        clock.bind().begin(
            s.clone(),
            c.clone(),
            t.clone(),
            on(&e, "deny_move"),
            value(m, "load_fraction"),
            if wait { 0.0 } else { delta },
            wait,
        )
    });
    if wait {
        if !grounded {
            set(m, "_rest_valid", false);
        }
        set(m, "batch_clocks", if grounded { 3i64 } else { 1i64 });
        return false;
    }
    #[cfg(feature = "net_pack")]
    if on(&t, "stamina_enabled") || !on(m, "perf_caches") {
        crate::net_sync::snap_stamina(s);
    }
    effects(m, s);
    switch_noclip(m, s, c, &t, &e);
    let id = crate::fps_state::value::<i64>(s, "mode");
    if id >= NOCLIP && crate::fps_state::value::<f64>(s, "wall_run_time") >= 0.0 {
        set(s, "wall_run_time", -1.0);
        set(s, "wall_run_spent", true);
        s.set("wall_run_cooldown_left", &t.get("wall_run_cooldown"));
    }
    if id != GROUND {
        set(m, "_rest_valid", false);
    }
    if let Some(mut custom) = mode(m, id) {
        let stock = stock_mode(&custom);
        if stock.is_none() && custom.call("_uses_crouch", &[]).booleanize() {
            crouch(m, s, c, delta);
        }
        let tun = custom_tun(m, s, c, &mut custom, stock);
        if let Some(tun) = tun {
            if batch {
                set(m, "batch_tun", tun);
                set(m, "batch_tun_custom", true);
                return false;
            }
            if full(m, s, c, delta, tun) {
                inc(m, "custom_native_ticks");
            } else if stock.is_none() {
                custom.call("_simulate", vslice![*s, *c, delta, *m]);
            }
        } else if stock.is_none() {
            custom.call("_simulate", vslice![*s, *c, delta, *m]);
        }
    } else if id == NOCLIP {
        fly(m, s, c, &t, &e, delta);
    } else {
        return false;
    }
    s.set("previous_buttons", &c.get("buttons"));
    true
}

fn tail(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64, crouched: bool) {
    if MOTOR.own(m) & 128 != 0 {
        m.call("_simulate_tail", vslice![*s, *c, delta, crouched]);
        return;
    }
    if !crouched {
        lap(m, 0);
        crouch(m, s, c, delta);
        lap(m, 1);
    }
    if matches!(crate::fps_state::value::<i64>(s, "mode"), GROUND | AIR) {
        let tick = fps_rows::tick(m);
        let tun = fps_rows::full(m, tick);
        full(m, s, c, delta, tun);
    }
    lap(m, 7);
    s.set("previous_buttons", &c.get("buttons"));
}

pub(crate) fn simulate(m: &mut Obj, s: Obj, c: Obj, delta: f64) {
    if MOTOR.own(m) & 1 != 0 {
        m.call("simulate", vslice![s, c, delta]);
        return;
    }
    stock_simulate(m, s, c, delta);
}

fn stock_simulate(m: &mut Obj, mut s: Obj, c: Obj, delta: f64) {
    if delta <= 0.0 {
        return;
    }
    let mut body = m.get("body").to::<Obj>();
    bodies::begin(&mut body);
    if !head(m, &mut s, &c, delta, false, false) {
        tail(m, &mut s, &c, delta, false);
    }
    bodies::end(&mut body);
}

fn settle_clocks(m: &mut Obj, s: &Obj, c: &Obj, delta: f64) {
    let clocks = number(m, "batch_clocks");
    if clocks != 0 {
        CLOCKS.with(|clock| {
            clock.bind().settle(
                s.clone(),
                c.clone(),
                m.get("tunables").to(),
                delta,
                clocks == 3,
            )
        });
        set(m, "batch_clocks", 0i64);
    }
}

pub(crate) fn crouch_now(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    if MOTOR.own(m) & 16 != 0 {
        m.call("batch_crouch_now", vslice![*s, *c, delta]);
        return;
    }
    stock_crouch_now(m, s, c, delta);
}

fn stock_crouch_now(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    if on(m, "_body_waits") {
        set(m, "_body_waits", false);
        bodies::begin(&mut m.get("body").to());
    }
    if on(m, "_crouch_pending") {
        set(m, "_crouch_pending", false);
        crouch(m, s, c, delta);
    }
}

pub(crate) fn resume(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    if MOTOR.own(m) & 4 != 0 {
        m.call("batch_resume", vslice![*s, *c, delta]);
        return;
    }
    stock_resume(m, s, c, delta);
}

pub(crate) fn cancel(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    if number(m, "batch_clocks") != 0 || on(m, "_crouch_pending") {
        crouch_now(m, s, c, delta);
        settle_clocks(m, s, c, delta);
    }
    set(m, "batch_clocks", 0i64);
    set(m, "_crouch_pending", false);
    set(m, "_body_waits", false);
    bodies::end(&mut m.get("body").to());
}

fn stock_resume(m: &mut Obj, s: &mut Obj, c: &Obj, delta: f64) {
    crouch_now(m, s, c, delta);
    settle_clocks(m, s, c, delta);
    tail(m, s, c, delta, true);
    bodies::end(&mut m.get("body").to());
}

pub(crate) fn refill(m: &mut Obj, s: &Obj, c: &Obj, delta: f64, row: &mut [f64]) {
    if MOTOR.own(m) & 8 != 0 {
        let data = PackedFloat64Array::from(&row[..]).to_variant();
        m.call("batch_refill", vslice![*s, *c, delta, data, 0i64]);
        row.copy_from_slice(data.to::<PackedFloat64Array>().as_slice());
        return;
    }
    let clocks = number(m, "batch_clocks");
    if clocks != 0 {
        CLOCKS.with(|clock| {
            clock.bind().settle_row(
                s.clone(),
                c.clone(),
                m.get("tunables").to(),
                delta,
                clocks == 3,
                PackedFloat64Array::from(&row[..]),
                0,
            )
        });
        set(m, "batch_clocks", 0i64);
    }
    fps_rows::input(m, s, c, delta, row);
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn prepare(
    m: &mut Obj,
    s: &mut Obj,
    c: &Obj,
    delta: f64,
    input: &Variant,
    meta: &Variant,
    row: usize,
    width: usize,
) -> i64 {
    if MOTOR.own(m) & 2 != 0 {
        return m
            .call(
                "batch_prepare",
                vslice![*s, *c, delta, *input, *meta, row as i64, width as i64],
            )
            .to();
    }
    stock_prepare(m, s, c, delta, input, meta, row, width)
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn stock_prepare(
    m: &mut Obj,
    s: &mut Obj,
    c: &Obj,
    delta: f64,
    input: &Variant,
    meta: &Variant,
    row: usize,
    width: usize,
) -> i64 {
    let mut body = m.get("body").to::<Obj>();
    bodies::begin(&mut body);
    set(m, "batch_clocks", 0i64);
    set(m, "batch_tun_custom", false);
    let t = m.get("tunables").to::<Obj>();
    let wait = width > 3 && can_wait(m, s, c, &t);
    if head(m, s, c, delta, true, wait) {
        bodies::end(&mut body);
        return DONE;
    }
    let custom = on(m, "batch_tun_custom");
    let states = on(m, "batch_states");
    let native_crouch = on(m, "batch_crouch") && states;
    let y = crate::fps_state::get(s, "position").to::<Vector3>().y;
    let mut pending = false;
    if !custom {
        lap(m, 0);
        pending = (native_crouch
            || number(m, "batch_stand_hulls") != 0
                && crate::fps_state::value::<f64>(s, "crouch_fraction") > 0.0)
            && !profiled(m);
        set(m, "_crouch_pending", pending);
        if !pending {
            crouch(m, s, c, delta);
        }
        lap(m, 1);
        if profiled(m)
            || pending && !native_crouch
            || !matches!(crate::fps_state::value::<i64>(s, "mode"), GROUND | AIR)
        {
            settle_clocks(m, s, c, delta);
            return DEFER;
        }
    }
    let at = (row * width) as i64;
    let native = bodies::batch(&mut body, meta, at, 0);
    m.set("batch_body", &native);
    if native.is_nil() {
        if custom {
            set(m, "batch_tun_custom", false);
            let tun = m.get("batch_tun").to();
            if full(m, s, c, delta, tun) {
                inc(m, "custom_native_ticks");
            } else if let Some(mut mode) = mode(m, crate::fps_state::value::<i64>(s, "mode"))
                && stock_mode(&mode).is_none()
            {
                mode.call("_simulate", vslice![*s, *c, delta, *m]);
            }
            s.set("previous_buttons", &c.get("buttons"));
            bodies::end(&mut body);
            return DONE;
        }
        settle_clocks(m, s, c, delta);
        return DEFER;
    }
    let clocks = number(m, "batch_clocks");
    if width > 3 {
        meta.call("set", vslice![at + 3, clocks]);
    }
    if custom {
        inc(m, "custom_native_ticks");
    } else {
        let tick = fps_rows::tick(m);
        let tun = fps_rows::full(m, tick);
        set(m, "batch_tun", tun);
    }
    let mut extra = [0.0; 27];
    fps_rows::extra(m, s, c, delta, states, &mut extra);
    let mut flags = extra[1] as i64;
    if pending {
        flags |= ROW_CROUCH | number(m, "batch_stand_hulls");
    }
    if !custom
        && states
        && on(m, "batch_events_allowed")
        && clocks != 0
        && (pending || crate::fps_state::get(s, "position").to::<Vector3>().y == y)
        && m.get("_batch_type")
            .try_to::<Obj>()
            .is_ok_and(|batch| on(&batch, "native_events"))
    {
        flags |= ROW_EVENTS;
    }
    extra[1] = flags as f64;
    for (index, value) in extra.iter().enumerate() {
        if states && (2..5).contains(&index) || index >= 11 && flags & 4 != 0 {
            continue;
        }
        input.call("set", vslice![(row * 27 + index) as i64, *value]);
    }
    READY
}

#[godot_api(secondary)]
impl GSSimFpsSettle {
    #[func]
    fn simulate(&self, mut motor: Obj, state: Obj, command: Obj, delta: f64) {
        stock_simulate(&mut motor, state, command, delta);
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn prepare(
        &self,
        mut motor: Obj,
        mut state: Obj,
        command: Obj,
        delta: f64,
        input: Variant,
        meta: Variant,
        row: i64,
        width: i64,
    ) -> i64 {
        stock_prepare(
            &mut motor,
            &mut state,
            &command,
            delta,
            &input,
            &meta,
            row as usize,
            width as usize,
        )
    }
    #[func]
    fn resume(&self, mut motor: Obj, mut state: Obj, command: Obj, delta: f64) {
        stock_resume(&mut motor, &mut state, &command, delta);
    }
    #[func]
    fn crouch_now(&self, mut motor: Obj, mut state: Obj, command: Obj, delta: f64) {
        stock_crouch_now(&mut motor, &mut state, &command, delta);
    }
    #[func]
    fn clocks(&self, mut motor: Obj, state: Obj, command: Obj, delta: f64) {
        settle_clocks(&mut motor, &state, &command, delta);
    }
    #[func]
    fn may_wait(&self, motor: Obj, state: Obj, command: Obj) -> bool {
        can_wait(&motor, &state, &command, &motor.get("tunables").to())
    }
    #[func]
    fn effects(&self, mut motor: Obj, state: Obj) {
        stock_effects(&mut motor, &state);
    }
    #[func]
    fn motor_state(&self, mut motor: Obj) -> Option<Gd<GSSimMotorState>> {
        motor_state(&mut motor)
    }
    #[func]
    fn release(&self, mut motor: Obj) {
        release(&mut motor);
    }
}
