//! The style row and its random stream belong to the bot. The mind holds the phase
//! across thinks and returns it before a change of weapon or a new life.
use crate::brain::GSSimBotMind;
use crate::random::next_unit;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Script;
use godot::prelude::*;

type Obj = Gd<Object>;
type Mind = Gd<GSSimBotMind>;
static STYLE: Stock = Stock::new(
    "gs_bot_style.gd",
    &["refresh", "home_to", "respawn", "engage", "on_kill"],
);
static SETTINGS: Stock = Stock::new("gs_bot_settings.gd", &["style_table"]);
static STREAM: Stock = Stock::new("gs_random_stream.gd", &["next_unit"]);

fn draw(rng: &mut Obj) -> f64 {
    if STREAM.own(rng) != 0 {
        return rng.call("next_unit", &[]).to();
    }
    next_unit(rng)
}

fn get(o: &Obj, name: &str) -> f64 {
    o.get(name).try_to_relaxed().unwrap_or_default()
}
fn set(o: &mut Obj, name: &str, value: impl ToGodot) {
    o.set(name, &value.to_variant());
}

fn roll(style: &mut Obj, rng: &mut Obj, v: f64) {
    set(style, "_rolled", true);
    let mut jitter = || v * (2.0 * draw(rng) - 1.0);
    set(style, "_j_range", 1.0 + jitter());
    set(style, "_j_strafe", 1.0 + jitter());
    set(style, "_j_aggr", 0.5 * jitter());
    set(style, "_j_patience", (1.0 + 2.0 * jitter()).max(0.2));
    set(style, "_j_peek", (1.0 + 2.0 * jitter()).max(0.2));
}

fn end(style: &mut Obj) {
    set(style, "phase", 0i64);
    set(style, "phase_until", f64::NEG_INFINITY);
    set(style, "spot", Vector3::INF);
    set(style, "_killed", false);
}

fn take_back(style: &mut Obj) {
    let Ok(mind) = style.get("_home").try_to::<Mind>() else {
        return;
    };
    let state = mind.bind().style_state();
    let s = state.as_slice();
    style.set("_home", &Variant::nil());
    set(style, "phase", s[0] as i64);
    set(style, "phase_until", s[1]);
    set(style, "phase_since", s[2]);
    for (i, name) in ["spot", "peek_spot", "threat", "face"].iter().enumerate() {
        let at = 3 + 3 * i;
        set(
            style,
            name,
            Vector3::new(s[at] as f32, s[at + 1] as f32, s[at + 2] as f32),
        );
    }
    set(style, "_exposed_since", s[15]);
    set(style, "_shots", s[16] as i64);
    set(style, "_peek_len", s[17]);
    set(style, "_flank", s[18]);
    for (i, name) in ["_reload_hide", "_killed", "_sneak", "_hold_crouch"]
        .iter()
        .enumerate()
    {
        set(style, name, s[19 + i] > 0.0);
    }
    set(style, "_vantage_next", s[23]);
}

fn state(style: &Obj) -> PackedFloat64Array {
    let mut row = PackedFloat64Array::from([
        get(style, "phase"),
        get(style, "phase_until"),
        get(style, "phase_since"),
    ]);
    for name in ["spot", "peek_spot", "threat", "face"] {
        let p = style.get(name).to::<Vector3>();
        row.extend([p.x, p.y, p.z].map(f64::from));
    }
    for name in ["_exposed_since", "_shots", "_peek_len", "_flank"] {
        row.push(get(style, name));
    }
    for name in ["_reload_hide", "_killed", "_sneak", "_hold_crouch"] {
        row.push(i64::from(style.get(name).booleanize()) as f64);
    }
    for name in ["_vantage_next", "_j_patience", "_j_peek"] {
        row.push(get(style, name));
    }
    row
}

fn play(style: &Obj) -> PackedFloat64Array {
    let row = style.get("row").to::<VarDictionary>();
    let fight = match row.at("fight").stringify().to_string().as_str() {
        "peek" => 1.0,
        "rush" => 2.0,
        _ => 0.0,
    };
    let camp = if row.at("roam").stringify() == "camp" {
        1.0
    } else {
        0.0
    };
    let mut values = PackedFloat64Array::from([fight, camp]);
    for key in ["peek", "hide", "patience"] {
        let value = row.at(key);
        if let Ok(span) = value.try_to::<AnyArray>()
            && span.len() == 2
        {
            values.push(span.at(0).try_to_relaxed::<f64>().unwrap_or_default());
            values.push(span.at(1).try_to_relaxed::<f64>().unwrap_or_default());
        } else {
            values.push(value.try_to_relaxed::<f64>().unwrap_or_default());
            values.push(f64::NAN);
        }
    }
    for key in ["reposition", "sneak", "flank", "cover_reload", "crouch"] {
        values.push(row.at(key).try_to_relaxed::<f64>().unwrap_or_default());
    }
    values
}

pub(crate) fn home(style: &mut Obj, mind: &mut Mind) -> bool {
    if STYLE.own(style) & 2 != 0 {
        return style.call("home_to", &[mind.to_variant()]).booleanize();
    }
    stock_home(style, mind)
}

fn stock_home(style: &mut Obj, mind: &mut Mind) -> bool {
    if style.get("_home") != mind.to_variant() {
        take_back(style);
        let key = style.get("_rng").to::<Obj>().get("_key").to();
        if !mind.bind_mut().style_load(state(style), key) {
            return false;
        }
        set(style, "_home", mind.clone());
        set(style, "_home_rev", -1i64);
    }
    let rev = style.get("rev");
    if style.get("_home_rev") != rev {
        if !mind.bind_mut().style_row(play(style)) {
            take_back(style);
            return false;
        }
        style.set("_home_rev", &rev);
    }
    true
}

/// A script constant. A subclass's constant map lists only its own, so the bases are walked.
fn constant(style: &Obj, name: &str) -> VarDictionary {
    let mut next = style.get_script();
    while let Some(mut script) = next {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return value.to();
        }
        next = script.get_base_script();
    }
    VarDictionary::new()
}

fn table(style: &Obj, settings: &Obj) -> VarDictionary {
    let mut base = settings.clone();
    loop {
        if SETTINGS.own(&base) != 0 {
            return base.call("style_table", &[]).to();
        }
        if let Ok(next) = base.get("_base").try_to::<Obj>() {
            base = next;
            continue;
        }
        let table = base.get("_style_table").to::<VarDictionary>();
        return if table.is_empty() {
            constant(style, "DEFAULTS")
        } else {
            table
        };
    }
}

fn pick(rows: &AnyArray, u: f64) -> i64 {
    let weight = |v: &Variant| {
        v.try_to::<VarDictionary>()
            .ok()
            .and_then(|d| d.get("weight"))
            .and_then(|w| w.try_to_relaxed::<f64>().ok())
            .unwrap_or(1.0)
            .max(0.0)
    };
    let total = rows.iter_shared().map(|v| weight(&v)).sum::<f64>();
    if total <= 0.0 {
        return -1;
    }
    let mut at = u * total;
    for (i, row) in rows.iter_shared().enumerate() {
        at -= weight(&row);
        if at < 0.0 {
            return i as i64;
        }
    }
    rows.len() as i64 - 1
}

fn apply(style: &mut Obj, given: VarDictionary, p: &Obj) {
    let rev = style.get("rev").to::<i64>() + 1;
    set(style, "rev", rev);
    let active = !given.is_empty();
    set(style, "active", active);
    let mut row = constant(style, "NEUTRAL").duplicate_shallow();
    for (key, value) in given.iter_shared() {
        row.set(&key, &value);
    }
    set(style, "row", row.clone());
    let scale = if active { get(p, "styles") } else { 0.0 };
    let factor = |name: &str| row.at(name).try_to_relaxed::<f64>().unwrap_or_default();
    let range = if active { get(style, "_j_range") } else { 1.0 };
    let strafe = if active { get(style, "_j_strafe") } else { 1.0 };
    let aggr = if active { get(style, "_j_aggr") } else { 0.0 };
    for (field, key, jitter, low) in [
        ("range_k", "range", range, 0.02),
        ("reach_k", "reach", 1.0, 0.05),
        ("strafe_k", "strafe", strafe, 0.0),
        ("burst_k", "burst", 1.0, 0.1),
    ] {
        set(
            style,
            field,
            ((1.0 + (factor(key) - 1.0) * scale) * jitter).max(low),
        );
    }
    set(style, "stop_b", factor("stop") * scale);
    set(style, "crouch_b", factor("crouch") * scale);
    set(style, "aggression_b", factor("aggression") * scale + aggr);
    set(style, "peek_b", factor("peek_chance") * scale);
}

pub(crate) fn refresh(style: &mut Obj, me: &Obj, settings: &Obj) {
    let stamp = super::sync::style_stamp(settings);
    let held = me.get("weapon_class");
    let revision = settings.get("revision");
    let changed = stamp != style.get("_table_stamp");
    if !changed && held == style.get("_held_name") && revision == style.get("_settings_rev") {
        return;
    }
    take_back(style);
    let name = held
        .try_to::<StringName>()
        .map(|key| GString::from(&key))
        .unwrap_or_else(|_| held.stringify());
    let restyle = changed || name != style.get("klass").to::<GString>();
    style.set("_held_name", &held);
    let p = settings.get("profile").to::<Obj>();
    let mut rng = style.get("_rng").to::<Obj>();
    if !style.get("_rolled").booleanize() {
        roll(style, &mut rng, get(&p, "style_variety"));
    }
    set(style, "klass", name.clone());
    style.set("_settings_rev", &revision);
    let mut picked = style.get("_picked").to::<VarDictionary>();
    if changed {
        picked.clear();
    }
    style.set("_table_stamp", &stamp);
    if restyle {
        end(style);
    }
    let mut given = VarDictionary::new();
    if !name.is_empty() && get(&p, "styles") > 0.0 {
        let rows = table(style, settings)
            .get(&name)
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .unwrap_or_else(crate::any_dict::no_array);
        let index = picked.get(&name).map_or_else(
            || {
                let index = pick(&rows, draw(&mut rng));
                picked.set(&name, index);
                index
            },
            |v| v.to(),
        );
        if let Some(row) = rows.get(index as usize) {
            given = row.to();
        }
    }
    apply(style, given, &p);
}

pub(crate) fn respawn(style: &mut Obj, settings: &Obj) {
    if STYLE.own(style) & 4 != 0 {
        style.call("respawn", &[settings.to_variant()]);
        return;
    }
    stock_respawn(style, settings);
}

fn stock_respawn(style: &mut Obj, settings: &Obj) {
    let profile = settings.get("profile").to::<Obj>();
    let v = get(&profile, "style_variety");
    let mut rng = style.get("_rng").to::<Obj>();
    take_back(style);
    end(style);
    set(style, "_vantage_next", f64::NEG_INFINITY);
    if v > 0.0 {
        let mut picked = style.get("_picked").to::<VarDictionary>();
        for key in picked.keys_array().iter_shared() {
            if draw(&mut rng) < v {
                picked.remove(&key);
            }
        }
    }
    roll(style, &mut rng, v);
    set(style, "klass", GString::from("\n"));
    set(style, "_settings_rev", -1i64);
}

pub(crate) fn event(style: &mut Obj, method: &StringName) {
    let kill = method == &StringName::from("on_kill");
    if STYLE.own(style) & (if kill { 16 } else { 8 }) != 0 {
        style.call(method, &[]);
        return;
    }
    stock_event(style, kill);
}

fn stock_event(style: &mut Obj, kill: bool) {
    if !style.get("active").booleanize() {
        return;
    }
    if kill {
        if let Ok(mut mind) = style.get("_home").try_to::<Mind>() {
            mind.bind_mut().style_kill();
        } else {
            set(style, "_killed", true);
        }
        return;
    }
    let mut rng = style.get("_rng").to::<Obj>();
    let mut mind = style
        .get("_home")
        .try_to::<Mind>()
        .ok()
        .unwrap_or_else(GSSimBotMind::new_gd);
    let keep = style.get("_home").is_nil();
    if keep {
        mind.bind_mut()
            .style_load(state(style), rng.get("_key").to());
        mind.bind_mut().style_row(play(style));
    }
    let counter = mind.bind_mut().style_engage(rng.get("_counter").to());
    set(&mut rng, "_counter", counter);
    if keep {
        set(style, "_home", mind);
        take_back(style);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBotStyleState {}

#[godot_api]
impl GSSimBotStyleState {
    #[func]
    fn refresh(&self, mut style: Obj, me: Obj, settings: Obj) {
        refresh(&mut style, &me, &settings);
    }
    #[func]
    fn respawn(&self, mut style: Obj, settings: Obj) {
        stock_respawn(&mut style, &settings);
    }
    #[func]
    fn engage(&self, mut style: Obj) {
        stock_event(&mut style, false);
    }
    #[func]
    fn pick_row(rows: AnyArray, u: f64) -> i64 {
        pick(&rows, u)
    }
    #[func]
    fn on_kill(&self, mut style: Obj) {
        stock_event(&mut style, true);
    }
    #[func]
    fn home_to(&self, mut style: Obj, mut mind: Mind) -> bool {
        stock_home(&mut style, &mut mind)
    }
}
