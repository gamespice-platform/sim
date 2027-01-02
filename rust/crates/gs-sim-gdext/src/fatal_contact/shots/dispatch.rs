//! The combat world attached to a roster is kept between ticks. Only changed rules and
//! surfaces cross into the world, and only a replacement hook asks a game script.
use super::GSSimFcShots;
use crate::any_dict::AnySet as _;
use crate::gs_combat::{direct, seats::GSSimBodySeats, shot_rows::GSSimShotRows};
use crate::gs_weapon::definitions;
use crate::stock::Stock;
use crate::world::GSSimWorld;
use godot::builtin::AnyDictionary;
use godot::classes::World3D;
use godot::prelude::*;

type Obj = Gd<Object>;
static WORLD: Stock = Stock::new(
    "gs_combat_native_world.gd",
    &[
        "bind",
        "reset",
        "prepare",
        "ready",
        "_clear_rows",
        "_send_rounds",
        "_send_space",
        "_send_rules",
        "_hooks",
        "_surface",
    ],
);
static BODIES: Stock = Stock::new(
    "gs_combat_native_bodies.gd",
    &["seat", "resend_vitals", "_send_bodies"],
);
static FC: Stock = Stock::new(
    "fc_native_combat.gd",
    &[
        "_hooks",
        "_flat",
        "_send_rounds",
        "_send_space",
        "_material_row",
    ],
);
static FLAT: Stock = Stock::new("gs_trace_flat.gd", &[]);
static PHYSICS: Stock = Stock::new("gs_trace_physics.gd", &[]);

fn obj(owner: &Obj, key: &str) -> Option<Obj> {
    owner.get(key).try_to().ok()
}
fn seats(native: &Obj) -> Option<Gd<GSSimBodySeats>> {
    native.get("_bodies").try_to().ok()
}
fn rows(native: &Obj) -> Option<Gd<GSSimShotRows>> {
    native.get("_rows").try_to().ok()
}

fn reset(native: &mut Obj) {
    if let Some(seats) = seats(native) {
        seats.bind().reset();
    }
    if let Some(rows) = rows(native) {
        rows.bind().reset();
    }
    native.get("_rules_sent").call("clear", &[]);
    native.get("_space_key").call("clear", &[]);
    native.set("_walls", &Variant::nil());
}

pub(crate) fn link(shots: &Obj, guns: &mut Obj) {
    let Some(mut native) = obj(shots, "native") else {
        return;
    };
    if !WORLD.extends(&native) || WORLD.own(&native) & 2 != 0 {
        native.call("reset", &[]);
    } else {
        reset(&mut native);
    }
    native.set("exporter", &guns.to_variant());
    native.set("defs", &guns.get("defs"));
    let callback =
        seats(&native).map_or_else(|| native.callable("owe"), |seats| seats.callable("owe"));
    guns.set("seated", &callback.to_variant());
}

pub(crate) fn bind(native: &mut Obj, manager: Variant) {
    if !WORLD.extends(native) || WORLD.own(native) & 3 != 0 {
        native.call("bind", &[manager]);
        return;
    }
    if manager == native.get("manager") {
        return;
    }
    reset(native);
    native.set("manager", &manager);
}

fn plain(native: &Obj, manager: &mut Obj) -> i64 {
    let Some(mut defs) = obj(native, "defs") else {
        return -1;
    };
    let kind = direct::kind(manager, StringName::default());
    definitions::type_of(&mut defs, &kind)
}

pub(crate) fn prepare(native: &mut Obj) {
    if !WORLD.extends(native) || WORLD.own(native) & 4 != 0 {
        native.call("prepare", &[]);
    } else if let Some(mut manager) = obj(native, "manager") {
        plain(native, &mut manager);
    }
}

pub(crate) fn seat(native: &mut Obj, ids: Variant) {
    if BODIES.extends(native)
        && BODIES.own(native) & 1 == 0
        && let Some(seats) = seats(native)
    {
        seats.bind().seat(native.clone(), ids.to());
    } else {
        native.call("seat", &[ids]);
    }
}

pub(super) fn resend(native: &mut Obj) {
    if BODIES.extends(native)
        && BODIES.own(native) & 2 == 0
        && let Some(seats) = seats(native)
    {
        seats.bind().resend_vitals(native.clone());
    } else {
        native.call("resend_vitals", &[]);
    }
}

fn valid(owner: &Obj, key: &str) -> bool {
    owner
        .get(key)
        .try_to::<Callable>()
        .is_ok_and(|f| f.is_valid())
}

fn hooks(native: &Obj, manager: &Obj, trace: &Obj, flat: bool) -> Option<&'static str> {
    if valid(manager, "pass_through_fn") {
        return Some("pass_through_fn is set");
    }
    if valid(manager, "limb_target_fn") {
        return Some("limb_target_fn is set");
    }
    if valid(manager, "rewind_fn") && !valid(native, "shown") {
        return Some("rewind_fn is set and nothing says who was shown where");
    }
    if let Some(resolver) = obj(manager, "resolver")
        && valid(&resolver, "adjust")
        && resolver.get("adjust") != native.get("adjust_known")
    {
        return Some("resolver.adjust is not the known one");
    }
    if !manager.get("is_authority").booleanize() {
        return Some("not the authority");
    }
    if flat {
        return None;
    }
    let known = trace.get_script().is_some_and(|script| {
        script
            .get_path()
            .to_string()
            .ends_with("/gs_trace_physics.gd")
            || native
                .get("known_traces")
                .try_to::<godot::builtin::AnyArray>()
                .is_ok_and(|scripts| scripts.iter_shared().any(|s| s == script.to_variant()))
    });
    if !PHYSICS.extends(trace) || !known {
        return Some("the map's trace is not a physics one");
    }
    if trace.get("_world").is_nil()
        || valid(trace, "material_shape_fn")
        || !trace.get("exclude_rids").to::<Array<Rid>>().is_empty()
    {
        return Some("the trace is unbound, names materials by shape or leaves bodies out");
    }
    None
}

fn material(native: &Obj, manager: &Obj, name: &StringName, pane: bool) -> [f64; 5] {
    let mut names = native.get("_materials").to::<Array<StringName>>();
    let number = names
        .iter_shared()
        .position(|id| id == *name)
        .unwrap_or_else(|| {
            let index = names.len();
            names.push(name);
            index
        });
    let mut resistance = 0.;
    let mut ricochet = false;
    if let Some(mut walls) = obj(native, "_walls") {
        static PEN: Stock = Stock::new("gs_penetration.gd", &["resistance_of"]);
        resistance = if PEN.extends(&walls) && PEN.own(&walls) == 0 {
            walls
                .get("materials")
                .to::<VarDictionary>()
                .get(name)
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or_else(|| walls.get("default_resistance").to::<f64>())
                .max(0.)
        } else {
            walls.call("resistance_of", vslice![*name]).to()
        };
        ricochet = native
            .get("_wall_ricochets")
            .try_to::<godot::builtin::AnyArray>()
            .is_ok_and(|values| {
                values
                    .iter_shared()
                    .any(|v| v.stringify() == GString::from(name))
            });
    }
    let sheet = manager
        .get("sheet_thickness")
        .to::<VarDictionary>()
        .get(name)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    [
        number as f64,
        resistance,
        f64::from(ricochet),
        sheet,
        f64::from(pane),
    ]
}

fn surface(native: &Obj) -> Callable {
    if WORLD.own(native) & 512 != 0 {
        return native.callable("_surface");
    }
    let id = native.instance_id();
    Callable::from_fn("GSSimFcShots.surface", move |args: &[&Variant]| {
        let answer = || -> Option<Variant> {
            let native = Obj::try_from_instance_id(id).ok()?;
            let manager = obj(&native, "manager")?;
            let trace = obj(&manager, "trace")?;
            let collider = args.first()?.try_to::<Obj>().ok()?;
            let name = trace
                .get("material_fn")
                .try_to::<Callable>()
                .ok()
                .filter(Callable::is_valid)
                .and_then(|call| {
                    crate::port_gs_physics::told(&call, &collider.to_variant())
                        .try_to_relaxed::<StringName>()
                        .ok()
                })
                .unwrap_or_default();
            let pane = collider.is_class("Node")
                && collider.has_method("hurt")
                && collider.has_method("is_broken");
            Some(
                PackedFloat64Array::from(&material(&native, &manager, &name, pane)[..])
                    .to_variant(),
            )
        };
        answer().unwrap_or_default()
    })
}

fn rules(native: &mut Obj, world: &mut Gd<GSSimWorld>, manager: &mut Obj) -> GString {
    let (Some(rules), Some(config)) = (obj(manager, "rules"), obj(manager, "config")) else {
        return "no damage rules".into();
    };
    let mut sent = VarDictionary::new();
    for field in [
        "friendly_fire",
        "friendly_scale",
        "friendly_reflect",
        "pass_through_team_mate_at_muzzle",
        "pass_through_team_mates",
        "self_damage",
        "hitzones",
        "critical_headshots",
        "critical_chance",
        "critical_scale",
        "falloff",
        "minimum",
        "maximum",
    ] {
        sent.set(field, &rules.get(field));
    }
    sent.set(
        "hit_groups",
        rules.get("hit_groups").booleanize()
            && obj(manager, "resolver").is_some_and(|r| !r.get("hit_groups").is_nil()),
    );
    sent.set("plain_type", plain(native, manager));
    sent.set("damage_scale", &config.get("damage_scale"));
    sent.set(
        "lag_compensation",
        config.get("lag_compensation").booleanize()
            && valid(manager, "rewind_fn")
            && valid(manager, "restore_fn"),
    );
    let seconds = config
        .get("max_rewind_ms")
        .try_to_relaxed::<f64>()
        .unwrap_or_default()
        * 0.001;
    sent.set(
        "max_rewind",
        seconds * config.get("tick_rate").to::<i64>() as f64,
    );
    let mut saved = native.get("_rules_sent").to::<AnyDictionary>();
    if saved.len() == sent.len()
        && sent
            .iter_shared()
            .all(|(name, value)| saved.get(&name) == Some(value))
    {
        return GString::new();
    }
    if !world
        .bind_mut()
        .set_damage_rules(sent.clone().upcast_any_dictionary())
    {
        return "the damage rules were refused".into();
    }
    saved.clear();
    for (name, value) in sent.iter_shared() {
        saved.set(&name, &value);
    }
    GString::new()
}

fn space(
    native: &mut Obj,
    world: &mut Gd<GSSimWorld>,
    manager: &Obj,
    trace: &Obj,
    flat: bool,
) -> GString {
    let mut key = Array::<i64>::new();
    key.push(trace.instance_id().to_i64());
    let mut corners = PackedVector3Array::new();
    let mut surfaces = Vec::new();
    let sheets = manager.get("sheet_thickness").hash_u32();
    if flat {
        let boxes = trace.get("boxes");
        let materials = trace.get("box_materials");
        let floor = trace.get("floor_y");
        for value in [&boxes, &materials, &floor] {
            key.push(value.hash_u32() as i64);
        }
        key.push(sheets as i64);
        if native.get("_space_key").to::<Array<i64>>() == key {
            return GString::new();
        }
        let boxes = boxes.to::<Array<Aabb>>();
        let labels = materials.to::<Array<StringName>>();
        surfaces.extend(material(native, manager, &StringName::default(), false));
        for (index, box_) in boxes.iter_shared().enumerate() {
            corners.push(box_.position);
            corners.push(box_.size);
            surfaces.extend(material(
                native,
                manager,
                &labels.get(index).unwrap_or_default(),
                false,
            ));
        }
        if !world.bind_mut().set_flat_walls(
            corners,
            PackedFloat64Array::from(surfaces.as_slice()),
            floor.to(),
        ) {
            return "the map's boxes were refused".into();
        }
    } else {
        let Some(space) = trace.get("_world").try_to::<Gd<World3D>>().ok() else {
            return "the trace is unbound".into();
        };
        let mask = trace.get("collision_mask").to::<i64>();
        let glass = if trace
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/fc_glass_trace.gd"))
        {
            obj(trace, "glass")
        } else {
            None
        };
        let panes = glass
            .as_ref()
            .map_or(0, |g| g.get("glass_mask").to::<i64>());
        let pane_key = glass.as_ref().filter(|_| panes != 0).map_or(0, |g| {
            varray![
                &g.get("centre"),
                &g.get("radius"),
                &g.get("world_mask"),
                &g.get("block_shots")
            ]
            .to_variant()
            .hash_u32() as i64
        });
        for value in [
            space.instance_id().to_i64(),
            mask,
            panes,
            sheets as i64,
            pane_key,
        ] {
            key.push(value);
        }
        if native.get("_space_key").to::<Array<i64>>() == key {
            return GString::new();
        }
        let mut sim = world.bind_mut();
        sim.set_space(space, mask, mask, surface(native));
        if let Some(g) = glass.filter(|_| panes != 0)
            && !sim.set_glass(
                g.get("centre").to(),
                g.get("radius").to(),
                panes,
                g.get("world_mask").to(),
                g.get("block_shots").booleanize(),
            )
        {
            return "the map's glass was refused".into();
        }
    }
    world.bind_mut().set_shown(native.get("shown").to());
    native.set("_space_key", &key.to_variant());
    GString::new()
}

pub(super) fn ready(native: &mut Obj, world: &Obj, fired: Variant, by_row: Variant) -> String {
    let sim = world.clone().try_cast::<GSSimWorld>().ok();
    if !FC.extends(native)
        || FC.own(native) != 0
        || WORLD.own(native) & (8 | 16 | 128) != 0
        || BODIES.own(native) & 4 != 0
        || sim.is_none()
    {
        return native
            .call("ready", &[fired, by_row])
            .stringify()
            .to_string();
    }
    let Some(mut world_sim) = sim else {
        return "no world".to_owned();
    };
    let (Some(rows), Some(seats), Some(mut manager)) =
        (rows(native), seats(native), obj(native, "manager"))
    else {
        return "no manager".to_owned();
    };
    rows.bind().clear();
    let Some(trace) = obj(&manager, "trace") else {
        return "the map's trace is not a physics one".to_owned();
    };
    let flat = FLAT.extends(&trace)
        && trace
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/gs_trace_flat.gd"));
    if let Some(reason) = hooks(native, &manager, &trace, flat) {
        return reason.to_owned();
    }
    let reason = seats.bind().send_bodies(native.clone());
    if !reason.is_empty() {
        return reason.to_string();
    }
    let reason =
        rows.bind()
            .send_rounds(native.clone(), world.clone(), fired.to(), by_row.to(), true);
    if !reason.is_empty() {
        return reason.to_string();
    }
    let reason = space(native, &mut world_sim, &manager, &trace, flat);
    if !reason.is_empty() {
        return reason.to_string();
    }
    rules(native, &mut world_sim, &mut manager).to_string()
}

fn listen(shots: &mut Obj, name: &str, target: Option<&Obj>, signal: &str, hook: &Callable) {
    if let Some(mut old) = obj(shots, name)
        && old.is_instance_valid()
        && old.is_connected(signal, hook)
    {
        old.disconnect(signal, hook);
    }
    shots.set(name, &target.cloned().to_variant());
    if let Some(mut target) = target.cloned()
        && target.has_signal(signal)
        && !target.is_connected(signal, hook)
    {
        target.connect(signal, hook);
    }
}

fn stock(of: &Obj, file: &str) -> bool {
    of.get_script()
        .is_some_and(|script| script.get_path().to_string().ends_with(file))
}

fn loading(shots: &mut Obj, loading: &Callable, changed: &Callable) -> bool {
    if let Ok(old) = shots.get("_loading_heard").try_to::<Callable>()
        && let Some(mut roster) = old.object()
        && roster.is_instance_valid()
        && roster.is_connected("loading_changed", changed)
    {
        roster.disconnect("loading_changed", changed);
    }
    shots.set("_loading_heard", &loading.to_variant());
    if !loading.is_valid() {
        return true;
    }
    let Some(mut roster) = loading.object() else {
        return false;
    };
    stock(&roster, "/gs_game_roster.gd")
        && loading.method_name() == Some("is_loading".into())
        && loading.get_bound_arguments_count() == 0
        && roster.connect("loading_changed", changed) == godot::global::Error::OK
}

/// Reconnect only when a table changed. A custom standing source opts out
/// of caching so the next turn asks every target again.
pub(crate) fn hear(shots: &Obj, effects: Option<Obj>, guard: Option<Obj>, game: &Obj) {
    static SHOTS: Stock = Stock::new("fc_rust_shots.gd", &["hear_standings", "_hear_loading"]);
    let mut shots = shots.clone();
    let own = SHOTS.own(&shots);
    if !SHOTS.extends(&shots) || own & 1 != 0 {
        shots.call("hear_standings", &[]);
        return;
    }
    let Some(rust) = obj(&shots, "rust") else {
        return;
    };
    let loading_fn = game
        .get("loading_fn")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let tells = if own & 2 != 0 {
        shots.call("_hear_loading", &[]).booleanize()
    } else {
        loading(&mut shots, &loading_fn, &rust.callable("loading_changed"))
    };
    shots.set("_rate_seen", &game.get("tick_rate"));
    if effects != obj(&shots, "_effects_heard") {
        listen(
            &mut shots,
            "_effects_heard",
            effects.as_ref(),
            "scales_changed",
            &rust.callable("stand_moved"),
        );
    }
    if guard != obj(&shots, "_guard_heard") {
        listen(
            &mut shots,
            "_guard_heard",
            guard.as_ref(),
            "granted",
            &rust.callable("guard_granted"),
        );
    }
    let keeps = effects
        .as_ref()
        .is_none_or(|of| stock(of, "/gs_effect_manager.gd") && of.has_signal("scales_changed"))
        && guard
            .as_ref()
            .is_none_or(|of| stock(of, "/gs_spawn_protection.gd"));
    if let Ok(native) = rust.clone().try_cast::<super::GSSimFcShots>() {
        native.bind().stand_anew(keeps);
    }
    if let Some(mut native) = obj(&shots, "native") {
        let moved = if keeps && tells {
            rust.callable("standings_moved")
        } else {
            Callable::invalid()
        };
        native.set("standing_moved", &moved.to_variant());
        if let Some(seats) = seats(&native) {
            seats.bind().ask_all();
        }
    }
}

#[godot_api(secondary)]
impl GSSimFcShots {
    #[func]
    fn bind_exporter(shots: Obj, mut guns: Obj) {
        link(&shots, &mut guns)
    }
}
