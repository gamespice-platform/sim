//! Compose authored reload phases, keys and prop tracks once per reload.
use super::{hand_model, rig_hooks::GSSimRigHooks};
use crate::{reload_seq::GSSimReloadSequence, stock::Stock};
use godot::prelude::*;
mod drum;
mod plan;
mod rounds;
use plan::Plan;
type Obj = Gd<Object>;
const AW: &str = "res://addons/fc_weapons/view/aw_reload_sequence.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_reload_sequence.gd";
const NATIVE: &str = "res://addons/fc_weapons/view/aw_reload_native.gd";
pub(crate) static AW_HOOKS: Stock = Stock::new(
    "aw_reload_sequence.gd",
    &[
        "compose",
        "_finish",
        "_add",
        "_send",
        "_magazine",
        "_revolver",
        "_launcher",
        "_tube",
        "_bolt",
        "_belt",
        "_rocket_muzzle",
        "left_hand",
        "right_offset",
        "holds_magazine",
        "props_at",
        "own_magazine_out",
        "bolt_back",
        "handle_reach",
        "bolt_stroke",
    ],
);
pub(super) static ZEE_HOOKS: Stock = Stock::new(
    "zee_reload_sequence.gd",
    &[
        "compose",
        "_finish",
        "_add",
        "_send",
        "_magazine",
        "_revolver",
        "_launcher",
        "_tube",
        "_bolt",
        "_belt",
    ],
);
fn hooks_for(zee: bool) -> &'static Stock {
    if zee { &ZEE_HOOKS } else { &AW_HOOKS }
}
fn name(key: &str) -> StringName {
    StringName::from(key)
}
fn constant(zee: bool, key: &str) -> VarDictionary {
    crate::any_dict::element(&hand_model::constant(if zee { ZEE } else { AW }, key))
}
fn array(v: &Variant) -> VarArray {
    v.try_to::<AnyArray>()
        .map(crate::any_dict::array)
        .unwrap_or_default()
}
fn dict(row: &VarDictionary, key: &str) -> VarDictionary {
    row.get(key)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v))
}
fn num(row: &VarDictionary, key: &str, default: f64) -> f64 {
    row.get(key)
        .map_or(default, |v| crate::game_frame::float(&v))
}
fn vector(row: &Variant) -> Vector3 {
    if let Ok(point) = row.try_to::<Vector3>() {
        return point;
    }
    let row = array(row);
    if row.len() != 3 {
        return Vector3::ZERO;
    }
    let value = |i| crate::game_frame::float(&row.at(i)) as f32;
    Vector3::new(value(0), value(1), value(2))
}
fn point(
    anchors: &VarDictionary,
    hand: Option<Variant>,
    mut at: StringName,
    mut offset: Vector3,
) -> Vector3 {
    if let Some(row) = hand {
        let row = array(&row);
        if row.len() == 2 && array(&row.at(1)).len() == 3 {
            at = StringName::from(&row.at(0).stringify());
            offset = vector(&row.at(1));
        }
    }
    anchors
        .get(&at)
        .or_else(|| anchors.get(&name("fore")))
        .map_or(Vector3::ZERO, |v| v.to())
        + offset
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn add(
    seq: &Obj,
    phase: StringName,
    weight: f64,
    gun: StringName,
    left_at: StringName,
    left_off: Vector3,
    right_at: StringName,
    right_off: Vector3,
) {
    let spec = crate::any_dict::element(&seq.get("_spec"));
    let anchors = crate::any_dict::element(&seq.get("_anchors"));
    let key = phase.to_string();
    let weight = num(&dict(&spec, "weights"), key.as_str(), weight).max(0.);
    let hands = dict(&dict(&spec, "hands"), key.as_str());
    let left = point(&anchors, hands.get("left"), left_at, left_off);
    let right =
        point(&anchors, hands.get("right"), right_at, right_off) - seq.get("_grip").to::<Vector3>();
    seq.get("phases").to::<VarArray>().push(
        &vdict! {"name"=>&phase,"w"=>weight,"gun"=>&gun,"left"=>left,"right"=>right}.to_variant(),
    );
}
fn reach(from: &VarArray, to: &mut VarArray, seconds: f64) {
    let dt = (to.at(0).to::<f64>() - from.at(0).to::<f64>()).abs() * seconds;
    let allowed = 400.0 * dt;
    let a = from.at(2).to::<Vector3>();
    let b = to.at(2).to::<Vector3>();
    let qa = crate::weapon_fx::aim::degrees(a).get_quaternion();
    let qb = crate::weapon_fx::aim::degrees(b).get_quaternion();
    let turn = (2.0 * qa.dot(qb).abs().min(1.0).acos()).to_degrees() as f64;
    if turn > allowed && turn > 0.0 {
        let k = (allowed / turn) as f32;
        to.set(
            1,
            from.at(1).to::<Vector3>().lerp(to.at(1).to::<Vector3>(), k),
        );
        to.set(2, a.lerp(b, k));
    }
}
fn limit(keys: &mut VarArray, seconds: f64) {
    if keys.len() < 3 {
        return;
    }
    for index in (1..keys.len() - 1).rev() {
        let current = keys.at(index).to::<VarArray>();
        let before = keys.at(index - 1).to::<VarArray>();
        let after = keys.at(index + 1).to::<VarArray>();
        if [1, 2]
            .into_iter()
            .all(|slot| current.at(slot) == before.at(slot) && current.at(slot) == after.at(slot))
        {
            keys.remove(index);
        }
    }
    if seconds <= 0.0 || keys.len() < 3 {
        return;
    }
    for index in 1..keys.len() - 1 {
        reach(&keys.at(index - 1).to(), &mut keys.at(index).to(), seconds);
    }
    for index in (1..keys.len() - 1).rev() {
        reach(&keys.at(index + 1).to(), &mut keys.at(index).to(), seconds);
    }
}
fn key(time: f64, position: Vector3, rotation: Vector3) -> Variant {
    varray![time, position, rotation].to_variant()
}
fn finish(seq: &mut Obj, zee: bool) {
    let phases = seq.get("phases").to::<VarArray>();
    let anchors = crate::any_dict::element(&seq.get("_anchors"));
    let spec = crate::any_dict::element(&seq.get("_spec"));
    let gun = constant(zee, "GUN");
    let own = if zee {
        VarDictionary::new()
    } else {
        dict(&spec, "poses")
    };
    let scale = num(&spec, "gun_scale", 1.) as f32;
    let total = phases
        .iter_shared()
        .map(|p| num(&p.to(), "w", 0.))
        .sum::<f64>()
        .max(0.0001);
    let fore = anchors.get(&name("fore")).map_or(Vector3::ZERO, |v| v.to());
    let rest = Vector3::ZERO;
    let mut left = varray![&key(0., fore, rest)];
    let mut right = varray![&key(0., rest, rest)];
    let mut poses = varray![&key(0., rest, rest)];
    let mut time = 0.0;
    let mut last = 0.0;
    let mut seated = -1.0;
    let mut release = -1.0;
    for row in phases.iter_shared() {
        let mut phase = row.to::<VarDictionary>();
        let start = time / total;
        time += num(&phase, "w", 0.);
        let end = time / total;
        phase.set("t0", start);
        phase.set("t1", end);
        let id = phase.at("name").to::<StringName>();
        if id == "seat" {
            seated = end;
        }
        if id == "release" {
            release = start;
        }
        if end - last < 0.004 {
            continue;
        }
        last = end;
        let pose = phase.at("gun").to::<StringName>();
        let row = own
            .get(&pose)
            .or_else(|| gun.get(&pose))
            .unwrap_or_else(|| gun.at(&name("rest")));
        let row = array(&row);
        left.push(&key(end, phase.at("left").to(), rest));
        right.push(&key(end, phase.at("right").to(), rest));
        poses.push(&key(
            end,
            vector(&row.at(0)) * scale,
            vector(&row.at(1)) * scale,
        ));
    }
    if last < 1.0 {
        left.push(&key(1., fore, rest));
        right.push(&key(1., rest, rest));
        poses.push(&key(1., rest, rest));
    }
    if !zee {
        limit(&mut poses, seq.get("_seconds").to());
        for row in seq.get("drum_keys").to::<VarArray>().iter_shared() {
            let mut key = row.to::<VarArray>();
            key.set(0, key.at(0).to::<f64>() / total);
        }
        seq.set(
            "_loaded_from",
            &if seated < 0.0 { 1.0 } else { seated }.to_variant(),
        );
        seq.set(
            "_seated_at",
            &if release < 0.0 { seated } else { release }.to_variant(),
        );
    }
    seq.set("left_keys", &left.to_variant());
    seq.set("right_keys", &right.to_variant());
    seq.set("gun_keys", &poses.to_variant());
    for prop in seq.get("props").to::<VarArray>().iter_shared() {
        let segments = prop.to::<VarDictionary>().at("segments").to::<VarArray>();
        for row in segments.iter_shared() {
            let mut row = row.to::<VarArray>();
            for i in 0..2 {
                row.set(i, (row.at(i).to::<f64>() / total).clamp(0., 1.));
            }
        }
    }
    let own = seq.get("own_out").to::<VarArray>();
    if own.len() == 2 {
        seq.set(
            "own_out",
            &varray![own.at(0).to::<f64>() / total, own.at(1).to::<f64>() / total].to_variant(),
        );
    }
    let hooks = if zee { &ZEE_HOOKS } else { &AW_HOOKS };
    if hooks.own(seq) & 8 != 0 {
        seq.call("_send", &[]);
    } else {
        send(seq, zee);
    }
}
fn keys(seq: &Obj, field: &str) -> PackedFloat64Array {
    let mut out = Vec::new();
    for row in seq.get(field).to::<VarArray>().iter_shared() {
        let row = row.to::<VarArray>();
        let at = row.at(1).to::<Vector3>();
        let turn = row.at(2).to::<Vector3>();
        out.extend([
            row.at(0).to::<f64>(),
            at.x as f64,
            at.y as f64,
            at.z as f64,
            turn.x as f64,
            turn.y as f64,
            turn.z as f64,
        ]);
    }
    PackedFloat64Array::from(out.as_slice())
}
fn send(seq: &mut Obj, zee: bool) {
    let style = seq.get("style").to::<StringName>();
    let own = seq.get("own_out").to::<VarArray>();
    let out = own.len() == 2;
    let anchors = crate::any_dict::element(&seq.get("_anchors"));
    let grip = seq.get("_grip").to::<Vector3>();
    let right = anchors
        .get(&name("right"))
        .map_or(Vector3::RIGHT, |v| v.to());
    let aim = if zee {
        Transform3D::IDENTITY
    } else {
        anchors
            .get(&name("to_aim"))
            .map_or(Transform3D::IDENTITY, |v| v.to())
    };
    let b = aim.basis;
    let axis = if zee {
        VarArray::new()
    } else {
        dict(&crate::any_dict::element(&seq.get("_spec")), "drum")
            .get("axis")
            .map_or_else(VarArray::new, |v| array(&v))
    };
    let turns = axis.len() >= 2;
    let head = PackedFloat64Array::from(
        &[
            (style == "bolt") as u8 as f64,
            (style == "magazine" || style == "pistol" || style == "cell") as u8 as f64,
            out as u8 as f64,
            if out { own.at(0).to() } else { 0. },
            if out { own.at(1).to() } else { 0. },
            turns as u8 as f64,
            if turns {
                crate::game_frame::float(&axis.at(0))
            } else {
                0.
            },
            if turns {
                crate::game_frame::float(&axis.at(1))
            } else {
                0.
            },
            grip.x as f64,
            grip.y as f64,
            grip.z as f64,
            right.x as f64,
            right.y as f64,
            right.z as f64,
            b.rows[0].x as f64,
            b.rows[0].y as f64,
            b.rows[0].z as f64,
            b.rows[1].x as f64,
            b.rows[1].y as f64,
            b.rows[1].z as f64,
            b.rows[2].x as f64,
            b.rows[2].y as f64,
            b.rows[2].z as f64,
            aim.origin.x as f64,
            aim.origin.y as f64,
            aim.origin.z as f64,
            0.,
        ][..],
    );
    let mut times = Vec::new();
    let mut drum = Vec::new();
    if !zee {
        let kinds = crate::any_dict::element(&hand_model::constant(NATIVE, "KINDS"));
        for row in seq.get("phases").to::<VarArray>().iter_shared() {
            let phase = row.to::<VarDictionary>();
            times.extend([
                kinds.get(&phase.at("name")).map_or(0., |v| v.to()),
                num(&phase, "t0", 0.),
                num(&phase, "t1", 0.),
            ]);
        }
        for key in seq.get("drum_keys").to::<VarArray>().iter_shared() {
            let key = key.to::<VarArray>();
            drum.extend([key.at(0).to::<f64>(), key.at(1).to::<f64>()]);
        }
    }
    let modes = if zee {
        constant(true, "MODES")
    } else {
        crate::any_dict::element(&hand_model::constant(NATIVE, "MODES"))
    };
    let mut parts = Vec::new();
    let mut segments = Vec::new();
    for (index, prop) in seq.get("props").to::<VarArray>().iter_shared().enumerate() {
        let prop = prop.to::<VarDictionary>();
        let own = !zee && prop.get("own").is_some_and(|v| v.booleanize());
        parts.extend([
            own as u8 as f64,
            if zee { 1. } else { num(&prop, "size", 1.) },
        ]);
        for segment in prop.at("segments").to::<VarArray>().iter_shared() {
            let row = segment.to::<VarArray>();
            let at = row.at(3).to::<Vector3>();
            let turns = !zee && row.len() >= 7;
            let ends = !zee && row.len() >= 8;
            let from = if turns {
                row.at(5).to::<Vector3>()
            } else {
                Vector3::ZERO
            };
            let to = if turns {
                row.at(6).to::<Vector3>()
            } else {
                Vector3::ZERO
            };
            let end = if ends {
                row.at(7).to::<Vector3>()
            } else {
                Vector3::ZERO
            };
            segments.extend([
                index as f64,
                row.at(0).to::<f64>(),
                row.at(1).to::<f64>(),
                modes.get(&row.at(2).stringify()).map_or(0., |v| v.to()),
                at.x as f64,
                at.y as f64,
                at.z as f64,
                if row.len() > 4 {
                    crate::game_frame::float(&row.at(4))
                } else {
                    0.
                },
                turns as u8 as f64,
                from.x as f64,
                from.y as f64,
                from.z as f64,
                to.x as f64,
                to.y as f64,
                to.z as f64,
                ends as u8 as f64,
                end.x as f64,
                end.y as f64,
                end.z as f64,
            ]);
        }
    }
    let mut native = if zee {
        let native = GSSimReloadSequence::new_gd();
        seq.set("_native", &native.to_variant());
        native
    } else {
        let own_samplers = (AW_HOOKS.own(seq) & 0x7f800 != 0).to_variant();
        seq.set("_own_samplers", &own_samplers);
        let Ok(native) = seq.clone().try_cast::<GSSimReloadSequence>() else {
            return;
        };
        native
    };
    let ok = native.bind_mut().set_rows(
        head,
        PackedFloat64Array::from(times.as_slice()),
        keys(seq, "left_keys"),
        keys(seq, "right_keys"),
        PackedFloat64Array::from(drum.as_slice()),
        PackedFloat64Array::from(parts.as_slice()),
        PackedFloat64Array::from(segments.as_slice()),
    );
    if !zee {
        seq.set("_composed", &ok.to_variant());
    }
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(super) fn compose(
    seq: &mut Obj,
    art: &Obj,
    anchors: VarDictionary,
    magazine: i64,
    left: i64,
    share: f64,
    seconds: f64,
    zee: bool,
) {
    let hooks = if zee { &ZEE_HOOKS } else { &AW_HOOKS };
    if hooks.own(seq) & 1 != 0 {
        if zee {
            seq.call("compose", vslice![*art, anchors, magazine, left, share]);
        } else {
            seq.call(
                "compose",
                vslice![*art, anchors, magazine, left, share, seconds],
            );
        }
        return;
    }
    stock(seq, Some(art), anchors, magazine, left, share, seconds, zee)
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn stock(
    seq: &mut Obj,
    art: Option<&Obj>,
    anchors: VarDictionary,
    magazine: i64,
    left: i64,
    share: f64,
    seconds: f64,
    zee: bool,
) {
    if !zee {
        seq.set("_composed", &false.to_variant());
        seq.set("_own_samplers", &false.to_variant());
        seq.set("_seated_at", &(-1.0f64).to_variant());
        if let Ok(mut native) = seq.clone().try_cast::<GSSimReloadSequence>() {
            native.bind_mut().reset_sequence();
        }
        seq.set("_seconds", &seconds.max(0.0).to_variant());
    }
    let spec = art.map_or_else(VarDictionary::new, |art| {
        crate::any_dict::element(&art.get("reload"))
    });
    let style = art.map_or_else(
        || name("generic"),
        |art| super::reload_begin::style(art, zee),
    );
    let grip = anchors.get(&name("grip")).map_or(Vector3::ZERO, |v| v.to());
    seq.set("_spec", &spec.to_variant());
    seq.set("_anchors", &anchors.to_variant());
    seq.set("_grip", &grip.to_variant());
    seq.set("style", &style.to_variant());
    let magazine = magazine.max(1);
    let left = left.clamp(0, magazine);
    let empty = left == 0;
    seq.set("empty", &empty.to_variant());
    let missing = (magazine - left).max(1);
    let spent = magazine - left;
    let length = anchors.get(&name("length")).map_or(0.5f64, |v| v.to());
    let real = constant(zee, "REAL_LENGTH")
        .get(&style)
        .map_or(0.8f64, |v| v.to());
    let scale = if !zee
        && spec.get("prop_real").is_some_and(|v| v.booleanize())
        && anchors.contains_key(&name("model_scale"))
    {
        anchors.at(&name("model_scale")).to::<f64>()
    } else {
        (length / real).clamp(0.3, 3.0)
    };
    seq.set(
        "prop_scale",
        &(scale * num(&spec, "prop_scale", 1.)).to_variant(),
    );
    let mut part = constant(zee, "PART")
        .get(&style)
        .map_or_else(|| name("box_magazine"), |v| v.to());
    if let Some(art) = art {
        let chosen = art.get("magazine_part").to::<StringName>();
        if !chosen.is_empty() {
            part = chosen;
        }
    }
    if let Some(chosen) = spec.get("part") {
        part = StringName::from(&chosen.stringify());
    }
    let eject = spec
        .get("eject")
        .map_or_else(|| "spent".into(), |v| v.stringify().to_string());
    let ejected = match eject.as_str() {
        "none" => 0,
        "all" => magazine,
        _ => spent,
    };
    let loaded = if eject == "all" { magazine } else { missing };
    match style.to_string().as_str() {
        "magazine" | "pistol" | "cell" => {
            if hooks_for(zee).own(seq) & 16 != 0 {
                seq.call("_magazine", vslice![part, style == "pistol"]);
            } else {
                Plan::new(seq, zee).magazine(part, style == "pistol");
            }
        }
        "revolver" => {
            seq.set("ejected", &ejected.to_variant());
            if hooks_for(zee).own(seq) & 32 != 0 {
                seq.call("_revolver", vslice![ejected, missing]);
            } else {
                Plan::new(seq, zee).revolver(ejected, missing);
            }
        }
        "launcher" => {
            seq.set("ejected", &ejected.to_variant());
            seq.set("loaded", &loaded.to_variant());
            if hooks_for(zee).own(seq) & 64 != 0 {
                seq.call("_launcher", vslice![ejected, loaded]);
            } else {
                Plan::new(seq, zee).launcher(ejected, loaded);
            }
        }
        "rocket_muzzle" => {
            seq.set("ejected", &0i64.to_variant());
            seq.set("loaded", &missing.to_variant());
            if hooks_for(zee).own(seq) & 1024 != 0 {
                seq.call("_rocket_muzzle", vslice![missing]);
            } else {
                Plan::new(seq, zee).rocket(missing);
            }
        }
        "rear_tube" | "cylinder" => {
            if style == "rear_tube" {
                seq.set("ejected", &0i64.to_variant());
                seq.set("loaded", &missing.to_variant());
                Plan::new(seq, false).rear_tube(missing, magazine - missing);
            } else {
                seq.set("ejected", &ejected.to_variant());
                seq.set("loaded", &loaded.to_variant());
                Plan::new(seq, false).cylinder(ejected, loaded);
            }
        }
        "tube" => {
            seq.set("loaded", &missing.to_variant());
            if hooks_for(zee).own(seq) & 128 != 0 {
                seq.call("_tube", vslice![missing, share]);
            } else {
                Plan::new(seq, zee).tube(missing, share);
            }
        }
        "bolt" => {
            seq.set("ejected", &i64::from(empty).to_variant());
            seq.set("loaded", &missing.to_variant());
            let clip = (num(&spec, "clip", 5.) as i64).max(1);
            let clips = 1 + (missing - 1) / clip;
            if hooks_for(zee).own(seq) & 256 == 0 {
                Plan::new(seq, zee).bolt(clips, part);
            } else if zee {
                seq.call("_bolt", vslice![clips]);
            } else {
                seq.call("_bolt", vslice![clips, part]);
            }
        }
        "belt" => {
            if hooks_for(zee).own(seq) & 512 != 0 {
                seq.call("_belt", vslice![left > 0]);
            } else {
                Plan::new(seq, zee).belt(left > 0);
            }
        }
        _ => return,
    }
    let hooks = if zee { &ZEE_HOOKS } else { &AW_HOOKS };
    if hooks.own(seq) & 2 != 0 {
        seq.call("_finish", &[]);
    } else {
        finish(seq, zee);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn reload_compose(
        mut seq: Obj,
        art: Option<Obj>,
        anchors: VarDictionary,
        magazine: i64,
        left: i64,
        share: f64,
        seconds: f64,
        zee: bool,
    ) {
        stock(
            &mut seq,
            art.as_ref(),
            anchors,
            magazine,
            left,
            share,
            seconds,
            zee,
        )
    }
    #[func]
    fn reload_rear_tube(mut seq: Obj, count: i64, left: i64) {
        Plan::new(&mut seq, false).rear_tube(count, left)
    }
    #[func]
    fn reload_cylinder(mut seq: Obj, eject: i64, count: i64) {
        Plan::new(&mut seq, false).cylinder(eject, count)
    }
    #[func]
    fn reload_revolver(mut seq: Obj, eject: i64, missing: i64, zee: bool) {
        Plan::new(&mut seq, zee).revolver(eject, missing)
    }
    #[func]
    fn reload_launcher(mut seq: Obj, eject: i64, count: i64, zee: bool) {
        Plan::new(&mut seq, zee).launcher(eject, count)
    }
    #[func]
    fn reload_rocket(mut seq: Obj, count: i64) {
        Plan::new(&mut seq, false).rocket(count)
    }
    #[func]
    fn reload_tube(mut seq: Obj, count: i64, share: f64, zee: bool) {
        Plan::new(&mut seq, zee).tube(count, share)
    }
    #[func]
    fn reload_bolt(mut seq: Obj, clips: i64, part: StringName, zee: bool) {
        Plan::new(&mut seq, zee).bolt(clips, part)
    }
    #[func]
    fn reload_belt(mut seq: Obj, stub: bool, zee: bool) {
        Plan::new(&mut seq, zee).belt(stub)
    }
    #[func]
    fn reload_magazine(mut seq: Obj, part: StringName, pistol: bool, zee: bool) {
        Plan::new(&mut seq, zee).magazine(part, pistol)
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn reload_add(
        seq: Obj,
        phase: StringName,
        weight: f64,
        gun: StringName,
        left_at: StringName,
        left_off: Vector3,
        right_at: StringName,
        right_off: Vector3,
    ) {
        add(
            &seq, phase, weight, gun, left_at, left_off, right_at, right_off,
        )
    }
    #[func]
    fn reload_finish(mut seq: Obj, zee: bool) {
        finish(&mut seq, zee)
    }
    #[func]
    fn reload_send(mut seq: Obj, zee: bool) {
        send(&mut seq, zee)
    }
}
