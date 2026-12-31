//! Hands a watched Zee gun to the shared `GSSimWorldAwake`, state and all, whenever its gun, action or person changes.
use super::{GSSimRigHooks, Obj, shot};
use crate::gs_weapon::{hand_model, prop};
use crate::stock::Stock;
use crate::world_awake::GSSimWorldAwake;
use godot::classes::{CollisionObject3D, Engine, SceneTree, Script};
use godot::prelude::*;

static PROVIDER: Stock = Stock::new(
    "zee_art_provider.gd",
    &["pose_two_handed", "sprint_world"],
);
static REST: Stock = Stock::new("zee_world_model.gd", &["_rest"]);
static MAG: Stock = Stock::new("zee_watched_magazine.gd", &["update", "hide"]);
const TICKS: &str = "res://addons/zee_weapons/view/zee_world_ticks.gd";
const PARTS: &str = "res://addons/zee_weapons/view/zee_reload_parts.gd";
/// The fractions of a throw between which the weapon is out of the hand (`THROW_RELEASE`, `THROW_BACK`).
const RELEASE: f64 = 0.36;
const BACK: f64 = 0.9;

fn provider(model: &Gd<Node3D>, hook: u32) -> Option<Obj> {
    let provider = model.get("art_provider").try_to::<Obj>().ok()?;
    (!PROVIDER.extends(&provider) || PROVIDER.own(&provider) & hook != 0).then_some(provider)
}

fn two_handed(model: &Gd<Node3D>, art: &Obj) -> bool {
    match art.get("hands").to::<i64>() {
        2 => true,
        0 => {
            let pose = art.get("pose").to::<StringName>();
            match provider(model, 1) {
                Some(mut own) => own.call("pose_two_handed", vslice![pose]).booleanize(),
                None => pose == "rifle" || pose == "heavy",
            }
        }
        _ => false,
    }
}

/// The offset and degrees a sprint carries the gun at: the art's own, else its pose's.
fn sprint(model: &Gd<Node3D>, art: &Obj) -> (Vector3, Vector3) {
    let offset = art.get("sprint_world_offset").to::<Vector3>();
    let degrees = art.get("sprint_world_rotation").to::<Vector3>();
    if offset.is_finite() && degrees.is_finite() {
        return (offset, degrees);
    }
    let pose = art.get("pose").to::<StringName>();
    let base = if let Some(mut own) = provider(model, 2) {
        let pair = crate::any_dict::array(own.call("sprint_world", vslice![pose]).to());
        let at = |i: usize| {
            pair.get(i)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or(Vector3::ZERO)
        };
        (at(0), at(1))
    } else if pose == "pistol" {
        (Vector3::ZERO, Vector3::new(30.0, 15.0, 0.0))
    } else if pose == "melee" || pose == "thrown" {
        (Vector3::ZERO, Vector3::new(-15.0, 0.0, 0.0))
    } else {
        (Vector3::ZERO, Vector3::new(0.0, 50.0, 0.0))
    };
    (
        if offset.is_finite() { offset } else { base.0 },
        if degrees.is_finite() { degrees } else { base.1 },
    )
}

/// Keys of [time, position, degrees], seven numbers each.
fn rows(keys: Variant) -> PackedFloat64Array {
    let mut rows = Vec::new();
    for key in crate::any_dict::array(keys.to()).iter_shared() {
        let key = crate::any_dict::array(key.to());
        let time = key.get(0).unwrap_or_default();
        rows.push(time.try_to_relaxed::<f64>().unwrap_or(0.0));
        for i in 1..3 {
            let v = key
                .get(i)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or(Vector3::ZERO);
            rows.extend([v.x, v.y, v.z].map(f64::from));
        }
    }
    PackedFloat64Array::from(rows.as_slice())
}

/// Lets go of the person's support grip, once.
fn support_off(model: &mut Gd<Node3D>) {
    if !model.get("_support_sent").booleanize() {
        return;
    }
    model.set("_support_sent", &false.to_variant());
    if let Some(mut person) = shot::person(model)
        && person.has_method("set_support_grip")
    {
        person.call("set_support_grip", vslice![Vector3::INF]);
    }
}

fn show(model: &mut Gd<Node3D>, shown: bool) {
    let mut model = model.clone().upcast::<Object>();
    if super::world(&model, 2048) {
        super::show_in_hand(&mut model, shown);
    } else {
        model.call("_show_in_hand", vslice![shown]);
    }
}

/// The registered magazine `art` reloads with, or "" for the built-in box.
fn magazine_of(art: Option<&Obj>) -> StringName {
    let Some(art) = art else {
        return StringName::default();
    };
    let part = art
        .get("reload")
        .to::<VarDictionary>()
        .get("part")
        .unwrap_or_else(|| art.get("magazine_part"));
    let part = StringName::from(&part.stringify());
    let registered = godot::tools::try_load::<Script>(PARTS).is_ok_and(|script| {
        script
            .get("_registered")
            .call("has", vslice![part])
            .booleanize()
    });
    if registered {
        part
    } else {
        StringName::default()
    }
}

/// The hidden magazine under `parent`, built on first use and again for another part.
fn magazine(watched: &mut Obj, parent: &mut Gd<Node3D>, art: Option<&Obj>) -> Option<Gd<Node3D>> {
    let part = magazine_of(art);
    if let Ok(mut mag) = watched.get("_mag").try_to::<Gd<Node3D>>() {
        if watched.get("_part").to::<StringName>() == part {
            return Some(mag);
        }
        mag.queue_free();
        watched.set("_mag", &Variant::nil());
    }
    let boxed = part.is_empty();
    watched.set("_part", &part.to_variant());
    watched.set("size", &(if boxed { 0.8f64 } else { 1.0 }).to_variant());
    let part = if boxed {
        StringName::from("box_magazine")
    } else {
        part
    };
    let mut mag = prop::build(part, true)?;
    mag.set_visible(false);
    parent.add_child(&mag);
    watched.set("_mag", &mag.to_variant());
    Some(mag)
}

fn watched(model: &mut Gd<Node3D>, art: &Obj, on: bool) -> Option<(Gd<Node3D>, f64)> {
    let mut watched = model.get("_watched_mag").try_to::<Obj>().ok()?;
    let own = if MAG.extends(&watched) {
        MAG.own(&watched)
    } else {
        u32::MAX
    };
    if !on {
        if own & 2 != 0 {
            watched.call("hide", &[]);
        } else if let Ok(mut mag) = watched.get("_mag").try_to::<Gd<Node3D>>() {
            mag.set_visible(false);
        }
        return None;
    }
    let mag = if own & 1 != 0 {
        watched
            .call("update", vslice![model.clone(), art.clone()])
            .try_to()
            .ok()?
    } else {
        magazine(&mut watched, model, Some(art))?
    };
    Some((mag, watched.get("size").to()))
}

/// Hands `model` to `native`. Everything a script may answer is asked before `native` is borrowed.
fn open(model: &mut Gd<Node3D>, native: &mut Gd<GSSimWorldAwake>) {
    let (Ok(weapon), Ok(holder), Ok(art), true) = (
        model.get("_weapon").try_to::<Gd<Node3D>>(),
        model.get("_holder").try_to::<Gd<Node3D>>(),
        model.get("_art").try_to::<Obj>(),
        model.is_inside_tree(),
    ) else {
        support_off(model);
        return;
    };
    let number = |model: &Gd<Node3D>, key: &str| model.get(key).to::<f64>();
    let flag = |model: &Gd<Node3D>, key: &str| model.get(key).booleanize();
    let person = shot::person(model);
    let support = model.get("_support_local").to::<Vector3>();
    let two = support.is_finite()
        && person
            .as_ref()
            .is_some_and(|p| p.has_method("set_support_grip"))
        && two_handed(model, &art);
    if !two {
        support_off(model);
    }
    let action = number(model, "_action");
    let hides = flag(model, "_action_hides");
    show(model, !(hides && (RELEASE..BACK).contains(&action)));

    let bit = |on: bool| if on { 1.0 } else { 0.0 };
    let reloading = flag(model, "_reloading");
    let blend = number(model, "_reload_blend");
    let wall = flag(model, "wall_response");
    let amount = number(model, "_wall_amount");
    let state = PackedFloat64Array::from([
        action,
        number(model, "_action_seconds"),
        bit(hides),
        number(model, "_kick"),
        bit(reloading),
        blend,
        number(model, "_reload_time"),
        number(model, "_reload_period"),
        1.0,
        0.0,
        0.0,
        0.0,
        number(model, "_sprint"),
        bit(flag(model, "_sprint_was_on")),
        bit(wall),
        number(model, "wall_rate"),
        number(model, "_wall_clock"),
        number(model, "_wall_target"),
        amount,
        RELEASE,
        BACK,
        1.0,
    ]);
    let keys = rows(model.get("_action_keys"));
    let rest = if REST.own(model) != 0 {
        model.call("_rest", &[]).to()
    } else {
        hand_model::world_rest(&model.clone().upcast())
    };
    let (offset, degrees) = sprint(model, &art);
    let probe = wall.then(|| {
        let facing = person
            .clone()
            .and_then(|p| p.try_cast::<Node3D>().ok())
            .unwrap_or_else(|| model.clone());
        let body = shot::body(model)
            .and_then(|b| b.try_cast::<CollisionObject3D>().ok())
            .map_or(Rid::Invalid, |b| b.get_rid());
        let muzzle = shot::follow(&model.clone().upcast())
            .unwrap_or_else(|| model.call("muzzle_transform", &[]).to());
        let muzzle = weapon.get_global_transform().affine_inverse() * muzzle.origin;
        (facing, body, muzzle)
    });
    let spare = watched(model, &art, reloading || blend > 0.0);
    let sent = flag(model, "_support_sent");
    let polled = person.is_some();

    let slot = native.bind_mut().open(
        model.clone(),
        holder,
        weapon,
        person,
        None,
        two,
        if two { support } else { Vector3::ZERO },
        sent,
    );
    model.set("_slot", &slot.to_variant());
    model.set("_awake_by", &native.to_variant());
    let tilt = number(model, "wall_tilt_per_m");
    let was = flag(model, "_wall_was");
    let mask = model.get("wall_mask").to::<i64>();
    let pull = number(model, "wall_max_pull");
    let range = number(model, "wall_probe_range");
    let offscreen = flag(model, "wall_probe_offscreen");
    let mut awake = native.bind_mut();
    awake.set_free_hand(slot, tilt, amount, was);
    if polled {
        awake.set_polled(slot);
    }
    awake.set_art(slot, rest, offset, degrees);
    awake.set_state(slot, state, keys);
    if let Some((facing, body, muzzle)) = probe {
        awake.set_wall_probe(slot, facing, body, mask, pull, muzzle);
        awake.set_wall_view(slot, range, offscreen);
    }
    if let Some((mag, size)) = spare {
        awake.set_spare(slot, mag, size);
    }
}

/// The game's one ticker and the awake it steps, made on the first gun.
fn shared() -> Option<Gd<GSSimWorldAwake>> {
    let tree = Engine::singleton()
        .get_main_loop()?
        .try_cast::<SceneTree>()
        .ok()?;
    let held = if tree.has_meta("zee_weapons_world_ticks") {
        tree.get_meta("zee_weapons_world_ticks")
            .try_to::<Gd<Node>>()
            .ok()
    } else {
        None
    };
    let mut ticks = match held {
        Some(ticks) => ticks,
        None => godot::tools::try_load::<Script>(TICKS)
            .ok()?
            .call("make_shared", &[])
            .try_to::<Gd<Node>>()
            .ok()?,
    };
    if let Ok(awake) = ticks.get("awake").try_to::<Gd<GSSimWorldAwake>>() {
        return Some(awake);
    }
    let made = ticks.call("make_awake", &[]);
    ticks.set("awake", &made);
    let awake = made.try_to::<Gd<GSSimWorldAwake>>().ok();
    ticks.set_process(awake.is_some());
    awake
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    /// `ZeeWorldModel._load_slot`: the end of the frame its gun, action or person changed in.
    #[func]
    fn zee_load_slot(mut model: Gd<Node3D>) {
        model.set("_open_asked", &false.to_variant());
        if model.get("_slot").to::<i64>() >= 0
            || !model.get("ticking").booleanize()
            || !model.get("_built").booleanize()
            || !model.is_inside_tree()
        {
            return;
        }
        if let Some(mut awake) = shared() {
            open(&mut model, &mut awake)
        }
    }
    #[func]
    fn zee_make_slot(mut model: Gd<Node3D>, mut native: Gd<GSSimWorldAwake>) {
        open(&mut model, &mut native)
    }
    #[func]
    fn zee_support_off(mut model: Gd<Node3D>) {
        support_off(&mut model)
    }
    #[func]
    fn zee_show_in_hand(mut model: Gd<Node3D>, shown: bool) {
        show(&mut model, shown)
    }
    #[func]
    fn zee_watched_magazine(
        mut watched: Obj,
        mut parent: Gd<Node3D>,
        art: Option<Obj>,
    ) -> Option<Gd<Node3D>> {
        magazine(&mut watched, &mut parent, art.as_ref())
    }
}
