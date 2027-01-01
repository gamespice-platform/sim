//! `GSWeaponHitscan`'s spread tick without the script: the twin's rows brought up to date from the behaviour's own
//! members, and one tick with the posture read from the context. The members written here are the cache the idle gate
//! and `weapon_rest` read.

use std::rc::Rc;

use godot::builtin::AnyDictionary;
use godot::classes::GDScript;
use godot::obj::NewGd;
use godot::prelude::*;
use gs_sim_weapon::{Frame, Posture, Rules, Tuning};

use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::weapon::GSSimWeaponSpread;

type Obj = Gd<Object>;

names!(Names {
    arsenal,
    tick_rate,
    crosshair_cone,
    def,
    tuning,
    id,
    use_interval_ticks,
    authored_tick_rate,
    state,
    revision,
    accuracy_revision,
    accuracy_class,
    spread,
    spread_moving,
    spread_speed_ref,
    spread_airborne,
    spread_crouched,
    bloom,
    bloom_max,
    bloom_recovery,
    bloom_delay_ticks,
    settle_ticks,
    spread_hip,
    spread_slide,
    spread_sprint,
    spread_flinch,
    bloom_crouch,
    spread_aim,
    enabled,
    scale,
    mult_hip,
    mult_aim,
    mult_stand,
    mult_walk,
    mult_run,
    mult_air,
    mult_sprint,
    mult_slide,
    mult_crouch,
    walk_speed,
    run_speed,
    recovery,
    max_spread,
    speed,
    airborne,
    crouched,
    aiming,
    sliding,
    sprinting,
    wall_running,
    tick,
    hurt_tick,
    spread_rules,
    tags,
    value,
    _pre_recoil_aim,
    _pre_recoil_crouch,
    _pre_recoil_move,
    _class,
    _class_key,
    _class_id,
    _class_key_set,
    _class_gen,
    _pre_hip,
    _pre_slide,
    _pre_sprint,
    _pre_flinch,
    _pre_crouch,
    _pre_aim,
    _pre_settle,
    _pre_delay,
    _native,
    _native_b,
    _native_b_rev,
    _native_def,
    _native_interval,
    _native_authored,
    _native_class,
    _native_rate,
    _native_framed,
    _native_rules,
    _native_rules_rev,
    _native_cone,
    _native_frame_rate,
    _gate_ok,
    _gate_def_rev,
    _gate_class_gen,
    _gate_revision,
    _loan,
    _shown,
    _shown_stale,
});

thread_local! {
    static NAMES: std::cell::OnceCell<Rc<Names>> = const { std::cell::OnceCell::new() };
}

fn cached() -> Rc<Names> {
    NAMES.with(|n| n.get_or_init(|| Rc::new(Names::default())).clone())
}

fn int(o: &Obj, name: &StringName) -> i64 {
    read(o, name)
}

fn float(o: &Obj, name: &StringName) -> f64 {
    read(o, name)
}

fn flag(o: &Obj, name: &StringName) -> bool {
    read(o, name)
}

fn first(o: &Obj, name: &StringName) -> i64 {
    read::<PackedInt64Array>(o, name).get(0).unwrap_or(0)
}

/// `GSWeaponBehaviour.running_tick_rate()`.
fn rate_of(k: &Names, h: &Obj) -> i64 {
    held::<Object>(h, &k.arsenal).map_or(0, |a| int(&a, &k.tick_rate))
}

fn scales(authored: i64, rate: i64) -> bool {
    authored > 0 && rate > 0 && rate != authored
}

/// `GSWeaponDef.ticks_at()`.
fn ticks_at(ticks: i64, authored: i64, rate: i64) -> i64 {
    if ticks <= 0 || !scales(authored, rate) {
        return ticks;
    }
    ((ticks as f64 * rate as f64 / authored as f64).round() as i64).max(1)
}

const EPOCH: &str = "res://addons/gs_weapon/core/gs_weapon_tuning_epoch.gd";
const ACCURACY: &str = "res://addons/gs_weapon/tuning/gs_weapon_accuracy_class.gd";

thread_local! {
    static CLASSES: VarDictionary = godot::tools::try_load::<GDScript>(ACCURACY)
        .map_or_else(|_| VarDictionary::new(), |script| script.get_script_constant_map());
}

fn table(key: &str) -> VarDictionary {
    CLASSES.with(|classes| {
        classes
            .get(key)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default()
    })
}

pub(super) fn accuracy_class(explicit: &GString, tags: &Variant, id: &StringName) -> GString {
    if !explicit.is_empty() {
        return if table("PRESETS").contains_key(explicit) {
            explicit.clone()
        } else {
            GString::new()
        };
    }
    let names = table("TAGS");
    if let Ok(tags) = tags.try_to::<godot::builtin::AnyArray>() {
        for tag in tags.iter_shared() {
            if let Some(class) = names.get(&StringName::from(&tag.stringify())) {
                return class.to();
            }
        }
    }
    let text = id.to_string().to_lowercase();
    let words = CLASSES.with(|classes| {
        classes
            .get("WORDS")
            .and_then(|v| v.try_to::<VarArray>().ok())
            .unwrap_or_default()
    });
    for pair in words.iter_shared() {
        let pair = pair.to::<VarArray>();
        if text.contains(&pair.at(0).stringify().to_string()) {
            return pair.at(1).to();
        }
    }
    GString::new()
}

pub(super) fn accuracy_row(class: &GString) -> VarDictionary {
    let presets = table("PRESETS");
    presets
        .get(class)
        .or_else(|| presets.get(""))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn accuracy_preset(class: &GString, key: &GString) -> f64 {
    accuracy_row(class)
        .get(key)
        .or_else(|| accuracy_row(&GString::new()).get(key))
        .map_or(0.0, |v| v.to())
}

/// Brings the behaviour's class presets up to date for [param def] and [param b] (either may be missing): the class is
/// resolved, and every preset read, only when the ballistics' `accuracy_class` or the definition's id moved.
fn sync_class(k: &Names, h: &mut Obj, def: Option<&Obj>, b: Option<&Obj>) {
    let explicit = b.map_or_else(GString::new, |b| read::<GString>(b, &k.accuracy_class));
    let id = def.map_or_else(StringName::default, |d| read::<StringName>(d, &k.id));
    if flag(h, &k._class_key_set)
        && explicit == read::<GString>(h, &k._class_key)
        && id == read::<StringName>(h, &k._class_id)
    {
        return;
    }
    let generation = int(h, &k._class_gen) + 1;
    write(h, &k._class_key_set, true);
    write(h, &k._class_gen, generation);
    if let Ok(mut epoch) = godot::tools::try_load::<GDScript>(EPOCH) {
        let next = epoch.get(&k.value).try_to_relaxed::<i64>().unwrap_or(0) + 1;
        epoch.set(&k.value, &next.to_variant());
    }
    write(h, &k._class_key, explicit.clone());
    write(h, &k._class_id, id.clone());
    let tags = def.map_or_else(|| VarArray::new().to_variant(), |d| d.get(&k.tags));
    let class = accuracy_class(&explicit, &tags, &id);
    write(h, &k._class, class.clone());
    let row = accuracy_row(&class);
    for (member, key) in [
        (&k._pre_hip, "spread_hip"),
        (&k._pre_slide, "spread_slide"),
        (&k._pre_sprint, "spread_sprint"),
        (&k._pre_flinch, "spread_flinch"),
        (&k._pre_crouch, "bloom_crouch"),
        (&k._pre_aim, "spread_aim"),
        (&k._pre_delay, "bloom_delay"),
        (&k._pre_settle, "settle"),
        (&k._pre_recoil_aim, "recoil_aim"),
        (&k._pre_recoil_crouch, "recoil_crouch"),
        (&k._pre_recoil_move, "recoil_move"),
    ] {
        let value = row.get(key).unwrap_or_else(|| 0.0f64.to_variant());
        h.set(member, &value);
    }
}

/// `GSWeaponHitscan._class_of`: the class of the behaviour [param h] firing [param b], its presets set with it.
pub(super) fn class_of(mut h: Obj, b: Option<Obj>) -> GString {
    let k = cached();
    let def = held::<Object>(&h, &k.def);
    sync_class(&k, &mut h, def.as_ref(), b.as_ref());
    read(&h, &k._class)
}

/// The behaviour's twin, made on first use.
fn twin_of(k: &Names, h: &mut Obj) -> Gd<GSSimWeaponSpread> {
    if let Some(twin) = held::<GSSimWeaponSpread>(h, &k._native) {
        return twin;
    }
    let twin = GSSimWeaponSpread::new_gd();
    write(h, &k._native, twin.clone());
    twin
}

/// The arsenal's `spread_rules` and whether it keeps a cone for a crosshair.
fn rules_of(k: &Names, h: &Obj) -> (Option<Obj>, bool) {
    let Some(arsenal) = held::<Object>(h, &k.arsenal) else {
        return (None, false);
    };
    let rules = held::<Object>(&arsenal, &k.spread_rules);
    let cone = rules.is_some() && flag(&arsenal, &k.crosshair_cone);
    (rules, cone)
}

/// The behaviour's twin with its rows up to date for [param b]; `None` while a row is refused.
pub(super) fn cones_for(mut h: Obj, b: &Obj) -> Option<Gd<GSSimWeaponSpread>> {
    let k = cached();
    let def = held::<Object>(&h, &k.def);
    sync_class(&k, &mut h, def.as_ref(), Some(b));
    let (rules, cone) = rules_of(&k, &h);
    let mut twin = twin_of(&k, &mut h);
    let ready = twin.bind_mut().ready_for(h, b.clone(), rules, cone);
    ready.then_some(twin)
}

static HITSCAN: Stock = Stock::new(
    "gs_weapon_hitscan.gd",
    &["spread_now", "_ballistics"],
);
static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["spread_now"]);
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);

/// `spread_now()` of a weapon's behaviour, degrees: the cone the next shot is spread by.
pub(crate) fn spread_now(behaviour: &Obj) -> f64 {
    let k = cached();
    let hitscan = HITSCAN.extends(behaviour);
    if hitscan && HITSCAN.own(behaviour) == 0 {
        return stock_spread(behaviour);
    }
    if !hitscan && BEHAVIOUR.extends(behaviour) && BEHAVIOUR.own(behaviour) == 0 {
        return 0.0;
    }
    let told = behaviour.clone().call("spread_now", &[]);
    told.try_to_relaxed().unwrap_or(0.0)
}

/// The stock hitscan's answer, its lent state taken back first.
pub(super) fn stock_spread(behaviour: &Obj) -> f64 {
    let k = cached();
    if !behaviour.get(&k._loan).is_nil() {
        super::loan::recall(&mut behaviour.clone());
    }
    shown(&k, behaviour)
}

/// The hitscan's kept cone, worked out again when a rule moved it.
fn shown(k: &Names, behaviour: &Obj) -> f64 {
    let state = super::loan::state(behaviour).to::<AnyDictionary>();
    if flag(behaviour, &k._shown_stale) {
        let ballistics = held::<Object>(behaviour, &k.def)
            .and_then(|def| held::<Object>(&def, &k.tuning))
            .filter(|tuning| BALLISTICS.extends(tuning));
        if let Some(b) = ballistics {
            let mut of = behaviour.clone();
            write(&mut of, &k._shown_stale, false);
            let cone = cones_for(of.clone(), &b).map_or(-1.0, |twin| {
                let mut blank = PackedFloat64Array::from(&[0.0; 9]);
                blank[8] = -1.0;
                twin.bind().spread(state.clone(), blank)
            });
            write(&mut of, &k._shown, cone);
        }
    }
    let kept = read::<f64>(behaviour, &k._shown);
    if kept >= 0.0 {
        return kept;
    }
    state
        .get("spread_now")
        .and_then(|cone| cone.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0)
}

/// `GSWeaponHitscan._tick` under the arsenal's own rules.
pub(super) fn advance_hitscan(mut h: Obj, b: Obj, ctx: Option<Obj>) {
    let k = cached();
    let (rules, _) = rules_of(&k, &h);
    let mut twin = twin_of(&k, &mut h);
    twin.bind_mut().advance_for(h, b, rules, ctx);
}

pub(super) fn definition_row(h: &mut Obj, def: &Obj, b: &Obj) -> PackedFloat64Array {
    let k = cached();
    sync_class(&k, h, Some(def), Some(b));
    let rate = rate_of(&k, h);
    PackedFloat64Array::from(&tuning_row_of(&k, h, def, b, rate)[..])
}

/// The 16 numbers of `GSSimWeaponSpread.set_tuning`, each accuracy term the field when 0 or more, else the class preset.
fn tuning_row_of(k: &Names, h: &Obj, def: &Obj, b: &Obj, rate: i64) -> [f64; 16] {
    let authored = int(def, &k.authored_tick_rate);
    let preset_rate = if rate > 0 {
        rate
    } else if authored > 0 {
        authored
    } else {
        64
    };
    // A tick count of the ballistics, else the class's seconds at the running rate.
    let class_ticks = |own: i64, preset: &StringName| {
        if own >= 0 {
            ticks_at(own, authored, rate)
        } else {
            (float(h, preset) * preset_rate as f64).round() as i64
        }
    };
    let delay = class_ticks(int(b, &k.bloom_delay_ticks), &k._pre_delay);
    let interval = ticks_at(int(def, &k.use_interval_ticks), authored, rate);
    let recovery = float(b, &k.bloom_recovery);
    let per_tick = if scales(authored, rate) {
        recovery * authored as f64 / rate as f64
    } else {
        recovery
    };
    let or_class = |field: &StringName, preset: &StringName| {
        let own = float(b, field);
        if own >= 0.0 { own } else { float(h, preset) }
    };
    [
        float(b, &k.spread),
        float(b, &k.spread_moving),
        float(b, &k.spread_speed_ref),
        float(b, &k.spread_airborne),
        float(b, &k.spread_crouched),
        float(b, &k.bloom),
        float(b, &k.bloom_max),
        per_tick,
        delay.max(interval + 1) as f64,
        class_ticks(int(b, &k.settle_ticks), &k._pre_settle) as f64,
        or_class(&k.spread_hip, &k._pre_hip),
        or_class(&k.spread_slide, &k._pre_slide),
        or_class(&k.spread_sprint, &k._pre_sprint),
        or_class(&k.spread_flinch, &k._pre_flinch),
        or_class(&k.bloom_crouch, &k._pre_crouch),
        or_class(&k.spread_aim, &k._pre_aim),
    ]
}

/// The frame's rules row; empty for no rules object.
fn rules_row(k: &Names, rules: Option<&Obj>, rate: i64) -> Vec<f64> {
    let Some(r) = rules else {
        return Vec::new();
    };
    let recovery = float(r, &k.recovery);
    let per_tick = if recovery > 0.0 {
        recovery / rate.max(1) as f64
    } else {
        1000.0
    };
    vec![
        if flag(r, &k.enabled) { 1.0 } else { 0.0 },
        float(r, &k.scale),
        float(r, &k.mult_hip),
        float(r, &k.mult_aim),
        float(r, &k.mult_stand),
        float(r, &k.mult_walk),
        float(r, &k.mult_run),
        float(r, &k.mult_air),
        float(r, &k.mult_sprint),
        float(r, &k.mult_slide),
        float(r, &k.mult_crouch),
        float(r, &k.walk_speed),
        float(r, &k.run_speed),
        per_tick,
        float(r, &k.max_spread),
    ]
}

fn posture_of(k: &Names, ctx: &Obj) -> Option<Posture> {
    let on = |name: &StringName| if flag(ctx, name) { 1.0 } else { 0.0 };
    Posture::from_row(&[
        float(ctx, &k.speed),
        on(&k.airborne),
        on(&k.crouched),
        on(&k.aiming),
        on(&k.sliding),
        on(&k.sprinting),
        on(&k.wall_running),
        int(ctx, &k.tick) as f64,
        int(ctx, &k.hurt_tick) as f64,
    ])
}

impl GSSimWeaponSpread {
    /// The rows brought up to date for [param h] holding ballistics [param b]: false when the tuning or frame row is
    /// refused.
    fn bring_up(
        &mut self,
        k: &Names,
        h: &mut Obj,
        b: &Obj,
        rules: Option<&Obj>,
        cone: bool,
    ) -> bool {
        let Some(def) = held::<Object>(h, &k.def) else {
            return false;
        };
        write(h, &k._gate_ok, false);
        let rate = rate_of(k, h);
        sync_class(k, h, Some(&def), Some(b));
        let class: GString = read(h, &k._class);
        let interval = int(&def, &k.use_interval_ticks);
        let authored = int(&def, &k.authored_tick_rate);
        let b_rev = first(b, &k.accuracy_revision);
        let same = self.tuning.is_some()
            && held::<Object>(h, &k._native_b).as_ref() == Some(b)
            && b_rev == int(h, &k._native_b_rev)
            && held::<Object>(h, &k._native_def).as_ref() == Some(&def)
            && rate == int(h, &k._native_rate)
            && interval == int(h, &k._native_interval)
            && authored == int(h, &k._native_authored)
            && class == read::<GString>(h, &k._native_class);
        if !same {
            self.tuning = Tuning::from_row(&tuning_row_of(k, h, &def, b, rate));
            if self.tuning.is_none() {
                write(h, &k._native_b, Variant::nil());
                return false;
            }
            write(h, &k._native_b, b.clone());
            write(h, &k._native_b_rev, b_rev);
            write(h, &k._native_def, def.clone());
            write(h, &k._native_rate, rate);
            write(h, &k._native_interval, interval);
            write(h, &k._native_authored, authored);
            write(h, &k._native_class, class.clone());
        }
        let rules_rev = rules.map_or(-1, |r| first(r, &k.revision));
        if !flag(h, &k._native_framed)
            || held::<Object>(h, &k._native_rules).as_ref() != rules
            || cone != flag(h, &k._native_cone)
            || rate != int(h, &k._native_frame_rate)
            || (rules.is_some() && rules_rev != int(h, &k._native_rules_rev))
        {
            write(h, &k._native_framed, false);
            let row = rules_row(k, rules, rate);
            let parsed = Rules::from_row(&row);
            self.frame = Frame {
                rules: parsed,
                cone,
                rate,
            };
            if !row.is_empty() && parsed.is_none() {
                return false;
            }
            write(h, &k._native_framed, true);
            match rules {
                Some(r) => write(h, &k._native_rules, r.clone()),
                None => write(h, &k._native_rules, Variant::nil()),
            }
            write(h, &k._native_rules_rev, rules_rev);
            write(h, &k._native_cone, cone);
            write(h, &k._native_frame_rate, rate);
        }
        // The field agreements the idle gate relies on: a write to any of them moves one of the three revisions.
        let sealed = held::<Object>(&def, &k.tuning).as_ref() == Some(b)
            && rate == int(h, &k._native_frame_rate)
            && flag(h, &k._class_key_set)
            && read::<GString>(b, &k.accuracy_class) == read::<GString>(h, &k._class_key)
            && read::<StringName>(&def, &k.id) == read::<StringName>(h, &k._class_id)
            && class == read::<GString>(h, &k._native_class)
            && interval == int(h, &k._native_interval)
            && authored == int(h, &k._native_authored);
        write(h, &k._gate_ok, sealed);
        write(h, &k._gate_def_rev, int(&def, &k._gate_revision));
        write(h, &k._gate_class_gen, int(h, &k._class_gen));
        true
    }

    /// Whether the rows last sent still say what would be sent now.
    fn holds(
        &self,
        k: &Names,
        h: &Obj,
        def: &Obj,
        b: &Obj,
        rules: Option<&Obj>,
        cone: bool,
    ) -> bool {
        flag(h, &k._gate_ok)
            && rate_of(k, h) == int(h, &k._native_rate)
            && int(def, &k._gate_revision) == int(h, &k._gate_def_rev)
            && first(b, &k.accuracy_revision) == int(h, &k._native_b_rev)
            && int(h, &k._class_gen) == int(h, &k._gate_class_gen)
            && held::<Object>(h, &k._native_rules).as_ref() == rules
            && cone == flag(h, &k._native_cone)
            && rules.is_none_or(|r| first(r, &k.revision) == int(h, &k._native_rules_rev))
    }

    /// One `_tick` of the behaviour on rows already up to date; the cone it computed is kept when there was a context.
    fn step(&self, k: &Names, h: &mut Obj, ctx: Option<&Obj>) {
        let Ok(state) = super::loan::state(h).try_to::<AnyDictionary>() else {
            return;
        };
        let posture = ctx.and_then(|c| posture_of(k, c));
        let shown = self.tuning.as_ref().map(|t| {
            any_dict::edit(state, |state| {
                let mut s = self.read(state);
                self.run(t, posture.as_ref(), &mut s, state)
            })
        });
        if let Some(shown) = shown
            && ctx.is_some()
        {
            write(h, &k._shown, shown);
        }
    }

    /// [method bring_up] for the script's `_native_ready`.
    pub(crate) fn ready_for(&mut self, mut h: Obj, b: Obj, rules: Option<Obj>, cone: bool) -> bool {
        self.bring_up(&cached(), &mut h, &b, rules.as_ref(), cone)
    }

    /// `GSWeaponHitscan._tick` past its two script-side steps (a lent state recalled, a stale cone refreshed).
    pub(crate) fn advance_for(&mut self, mut h: Obj, b: Obj, rules: Option<Obj>, ctx: Option<Obj>) {
        let k = cached();
        let cone = rules.is_some()
            && held::<Object>(&h, &k.arsenal).is_some_and(|a| flag(&a, &k.crosshair_cone));
        if ctx.is_some() {
            write(&mut h, &k._shown_stale, false);
        }
        let held_rows = held::<Object>(&h, &k.def).is_some_and(|def| {
            held::<Object>(&h, &k._native_def).as_ref() == Some(&def)
                && self.holds(&k, &h, &def, &b, rules.as_ref(), cone)
        });
        if held_rows || self.bring_up(&k, &mut h, &b, rules.as_ref(), cone) {
            self.step(&k, &mut h, ctx.as_ref());
        }
    }

    /// The tuning row the behaviour [param h] would send for [param b].
    pub(crate) fn row_for(&self, mut h: Obj, b: Obj) -> PackedFloat64Array {
        let k = cached();
        let Some(def) = held::<Object>(&h, &k.def) else {
            return PackedFloat64Array::new();
        };
        definition_row(&mut h, &def, &b)
    }
}

pub(super) fn ready_rest(behaviour: &mut Obj) -> i64 {
    let Some(b) = super::behaviour::ballistics(behaviour) else {
        return 2;
    };
    if !behaviour.get("_loan").is_nil() {
        super::loan::recall(behaviour);
    }
    let Some(twin) = cones_for(behaviour.clone(), &b) else {
        return 0;
    };
    let state = super::loan::state(behaviour).to::<AnyDictionary>();
    let state = any_dict::read(state);
    let twin = twin.bind();
    let Some(t) = twin.tuning.as_ref() else {
        return 0;
    };
    i64::from(gs_sim_weapon::rests(t, &twin.frame, &twin.read(&state)))
}

pub(super) fn take_rest(b: &mut Obj) {
    let mut state = super::loan::state(b).to::<VarDictionary>();
    // `GSWeaponHitscan._SINCE` is a StringName: a String key inserted here would differ from a full tick's.
    let key = StringName::from("since_use").to_variant();
    let since = state
        .get(&key)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(gs_sim_weapon::NEVER);
    state.set(&key, (since + 1).min(gs_sim_weapon::NEVER));
    b.set("_shown_stale", &true.to_variant());
}

/// The idle row of a stock hitscan, with the same tuning and posture as its full tick.
pub(super) fn idle_row(behaviour: &mut Obj, row: &[f64], rest: bool) -> i64 {
    let Some(b) = super::behaviour::ballistics(behaviour) else {
        return 0;
    };
    if !behaviour.get("_loan").is_nil() {
        super::loan::recall(behaviour);
    }
    let Some(twin) = cones_for(behaviour.clone(), &b) else {
        return 0;
    };
    let k = cached();
    let state = super::loan::state(behaviour).to::<AnyDictionary>();
    let (_, cone) = rules_of(&k, behaviour);
    let shown = any_dict::edit(state, |s| twin.bind().idle_on(s, row, rest && !cone));
    if shown == -1.0 {
        return 0;
    }
    super::loan::apply(behaviour, shown);
    if shown == -2.0 { 2 } else { 1 }
}
