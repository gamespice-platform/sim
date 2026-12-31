//! Set up a reload from the held model and its ammunition count.
use super::{aw_dress, hand_model, reload, rig_hooks::GSSimRigHooks, zee};
use crate::{reload_seq, stock::Stock};
use godot::classes::Script;
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/view/aw_reload_sequence.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_reload_sequence.gd";
const CUES: &str = "res://addons/fc_weapons/view/aw_reload_cues.gd";
const AW_PROPS: &str = "res://addons/fc_weapons/view/aw_reload_props.gd";
const ZEE_PROPS: &str = "res://addons/zee_weapons/view/zee_reload_props.gd";
static AW_VIEW: Stock = Stock::new("aw_view_model.gd", &["on_reload_begin", "_in_holder"]);
static ZEE_VIEW: Stock = Stock::new("zee_view_model.gd", &["on_reload_begin"]);
fn name(key: &str) -> StringName {
    StringName::from(key)
}
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
fn number(row: &VarDictionary, key: &str, default: f64) -> f64 {
    row.get(key).map_or(default, |v| v.to())
}
pub(super) fn style(art: &Obj, zee: bool) -> StringName {
    let row = crate::any_dict::element(&art.get("reload"));
    let named = row
        .get("style")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    let path = if zee { ZEE } else { AW };
    if hand_model::constant(path, "STYLES")
        .call("has", &vslice![named])
        .booleanize()
    {
        return named;
    }
    let pose = art.get("pose").to::<StringName>();
    if pose == "melee" || pose == "thrown" || pose == "fists" {
        return name("generic");
    }
    let part = art.get("magazine_part").to::<StringName>();
    if part == "cell" {
        return name("cell");
    }
    if part == "ammo_box" {
        return name("belt");
    }
    let pose_path = if zee {
        hand_model::ZEE_POSE
    } else {
        hand_model::AW_POSE
    };
    let keys = art.get("reload_keys");
    if keys == hand_model::constant(pose_path, "RELOAD_KEYS_REVOLVER") {
        return name("revolver");
    }
    if art.get("magazine_loose").booleanize() {
        if art.get("bolt_pull").to::<Vector3>().length_squared() > 0.000001 {
            return name("bolt");
        }
        if keys == hand_model::constant(pose_path, "RELOAD_KEYS_BREAK") {
            return name("launcher");
        }
        return name("tube");
    }
    name(if pose == "pistol" {
        "pistol"
    } else {
        "magazine"
    })
}

pub(super) fn anchors(
    grip: Vector3,
    fore: Vector3,
    muzzle: Vector3,
    well: Variant,
    overrides: VarDictionary,
    to_aim: Transform3D,
    zee: bool,
) -> VarDictionary {
    let axis = fore - grip;
    let dir = if axis.length() > 0.001 {
        axis.normalized()
    } else {
        Vector3::FORWARD
    };
    let length = (axis.length() / 0.32).max(0.1);
    let up = (Vector3::UP - dir * dir.dot(Vector3::UP)).normalized_or_zero();
    let right = dir.cross(up).normalized_or_zero();
    let rear = grip - dir * 0.30 * length;
    let rise = 0.07 * length;
    let at = |a: f32| rear + dir * a * length;
    let well = well
        .try_to::<Vector3>()
        .unwrap_or_else(|_| at(0.40) - up * 0.01 * length);
    let port = at(0.42) + up * rise + right * 0.025 * length;
    let mut out = VarDictionary::new();
    for (key, point) in [
        ("grip", grip),
        ("fore", fore),
        ("muzzle", muzzle),
        ("well", well),
        ("port", port),
        ("bolt", at(0.34) + up * rise + right * 0.07 * length),
        ("cover", at(0.40) + up * (rise + 0.045 * length)),
        (
            "cylinder",
            at(0.42) + up * rise * 0.7 - right * 0.03 * length,
        ),
        ("breech", at(0.40) + up * rise),
        ("under", at(0.50) - up * 0.01 * length),
        ("right", right),
        ("up", up),
        ("dir", dir),
        ("below", well + Vector3::new(0., -0.22, 0.08)),
        ("pouch", fore + Vector3::new(-0.12, -0.34, 0.14)),
        ("near", well + Vector3::new(-0.07, -0.13, 0.07)),
    ] {
        out.set(&name(key), point);
    }
    out.set(&name("length"), length);
    if !zee {
        out.set(
            &name("slide"),
            at(0.40) + up * rise * 0.5 - right * 0.09 * length,
        );
        out.set(&name("rear"), grip - dir * 0.05 * length + up * rise * 0.6);
        out.set(&name("pouch_low"), fore + Vector3::new(-0.12, -0.49, 0.29));
        out.set(&name("show"), well + Vector3::new(-0.085, -0.06, -0.04));
        out.set(&name("clip"), port + Vector3::new(-0.01, 0.025, 0.0));
    }
    for (key, value) in overrides.iter_shared() {
        let point = if let Ok(vector) = value.try_to::<Vector3>() {
            vector
        } else if let Ok(row) = value.try_to::<AnyArray>()
            && row.len() == 3
        {
            let row = crate::any_dict::array(row);
            Vector3::new(
                row.at(0).to::<f64>() as f32,
                row.at(1).to::<f64>() as f32,
                row.at(2).to::<f64>() as f32,
            )
        } else {
            continue;
        };
        out.set(&StringName::from(&key.stringify()), to_aim * point);
    }
    out
}
fn map(row: &VarDictionary, key: &str) -> VarDictionary {
    row.get(key)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v))
}
pub(super) fn cues(seq: &Obj) -> VarArray {
    let mut out = VarArray::new();
    let Ok(phases) = seq
        .get("phases")
        .try_to::<AnyArray>()
        .map(crate::any_dict::array)
    else {
        return out;
    };
    let style = seq.get("style").to::<StringName>();
    let table = crate::any_dict::element(&hand_model::constant(CUES, "TABLE"))
        .get(&style)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v));
    let numbered = crate::any_dict::element(&hand_model::constant(CUES, "NUMBERED"))
        .get(&style)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v));
    let bolts = crate::any_dict::element(&hand_model::constant(CUES, "BOLT_HOME"));
    let empty = seq.get("empty").booleanize();
    let has_drop = phases.iter_shared().any(|phase| {
        crate::any_dict::element(&phase)
            .at("name")
            .to::<StringName>()
            == "drop"
    });
    let mut events = Vec::new();
    for phase in phases.iter_shared() {
        let phase = crate::any_dict::element(&phase);
        let key = phase.at("name").to::<StringName>();
        let mut rows = table
            .get(&key)
            .map_or_else(VarArray::new, |v| crate::any_dict::array(v.to()));
        for (prefix, row) in numbered.iter_shared() {
            if key
                .to_string()
                .starts_with(prefix.stringify().to_string().as_str())
            {
                rows = varray![row];
            }
        }
        let t0 = number(&phase, "t0", 0.);
        let t1 = number(&phase, "t1", 0.);
        let mut add = |row: Variant| {
            let row = crate::any_dict::array(row.to());
            let time = (t0 + (t1 - t0) * row.at(0).to::<f64>()).clamp(0., 1.);
            events.push((time,vdict!{"t"=>time,"cue"=>&row.at(1),"db"=>row.at(2).to::<f64>(),"phase"=>&key.clone()}));
        };
        for row in rows.iter_shared() {
            add(row);
        }
        if (style == "magazine" || style == "pistol")
            && (key == "drop" || empty && key == "mag_out" && !has_drop)
        {
            add(hand_model::constant(CUES, "DROP"));
        }
        if key == "seat"
            && seq.get("held_open").booleanize()
            && let Some(cue) = bolts.get(&style)
        {
            events.push((t1, vdict! {"t"=>t1,"cue"=>&cue,"db"=>-2.0f64,"phase"=>&key}));
        }
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, event) in events {
        out.push(&event);
    }
    out
}
fn begin_stock(
    view: &mut Obj,
    left: i64,
    magazine: i64,
    share: f64,
    seconds: f64,
    zee: bool,
) -> Option<()> {
    if zee {
        zee::end_sequence(view);
    } else {
        if view.get("_seq").is_nil()
            && view
                .get("_art")
                .try_to::<Obj>()
                .is_ok_and(|art| !crate::any_dict::element(&art.get("last_shot")).is_empty())
        {
            reload::rounds(view, left);
        }
        reload::end(view);
    }
    let art = view.get("_art").try_to::<Obj>().ok()?;
    let weapon = view.get("_weapon").try_to::<Model>().ok()?;
    let mut holder = view.get("_holder").try_to::<Model>().ok()?;
    let rules = view.get("feel_rules").try_to::<Obj>().ok()?;
    if rules.get("reload_detail").to::<f64>() <= 0.0 || style(&art, zee) == "generic" {
        return None;
    }
    let to_aim = holder.get_transform();
    let spec = crate::any_dict::element(&art.get("reload"));
    let overrides = map(&spec, "anchors");
    let mut well = if view.get("_has_well").booleanize() && spec.is_empty() {
        view.get("_well")
    } else {
        Variant::nil()
    };
    let own = if !zee {
        reload_seq::own_magazine(&mut view.clone().try_cast::<Node3D>().ok()?)
    } else {
        None
    };
    let seat = own.as_ref().map(|own| {
        let relative = if AW_VIEW.own(view) & 2 != 0 {
            view.call("_in_holder", &vslice![own]).to::<Transform3D>()
        } else {
            aw_dress::relative(own, &holder)
        };
        let centre = zee::dress::bounds(own, own).center();
        if !overrides.contains_key("well") {
            well = (to_aim * relative * centre).to_variant();
        }
        (relative, centre)
    });
    let model = to_aim * weapon.get_transform();
    let mut points = anchors(
        view.get("_grip_at").to(),
        view.get("_fore_at").to(),
        model * view.get("_muzzle").to::<Vector3>(),
        well,
        overrides,
        to_aim,
        zee,
    );
    let mut seq = script(if zee { ZEE } else { AW })?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    if zee {
        super::reload_phase::compose(&mut seq, &art, points, magazine, left, share, 0., true);
    } else {
        points.set(&name("to_aim"), model);
        points.set(&name("model_scale"), model.basis.get_scale().x);
        seq.set(
            "drop_always",
            &(rules.get("reload_drop").to::<f64>() >= 0.5).to_variant(),
        );
        seq.set(
            "charge_always",
            &(rules.get("reload_charge").to::<f64>() >= 0.5).to_variant(),
        );
        seq.set("mag_gone", &view.get("_mag_gone"));
        seq.set(
            "held_open",
            &(view.get("_bolt_hold").to::<f64>() > 0.0).to_variant(),
        );
        super::reload_phase::compose(
            &mut seq, &art, points, magazine, left, share, seconds, false,
        );
    }
    if seq.get("phases").call("is_empty", &[]).booleanize() {
        return None;
    }
    view.set("_seq", &seq.to_variant());
    view.set("_seq_ran", &false.to_variant());
    if !zee {
        if !seq.get("held_open").booleanize() {
            view.set("_worked", &art.get("bolt_node"));
        }
        if let Some(node) = map(&spec, "drum").get("node") {
            let drum = weapon
                .find_child_ex(&node.stringify())
                .owned(false)
                .done()
                .and_then(|child| child.try_cast::<Node3D>().ok());
            view.set("_drum", &drum.to_variant());
            view.set(
                "_drum_rest",
                &drum
                    .map_or(Transform3D::IDENTITY, |part| part.get_transform())
                    .to_variant(),
            );
        }
        view.set("_cue_plan", &cues(&seq).to_variant());
        view.set("_cue_next", &0i64.to_variant());
    }
    let pose = view.get("_pose").try_to::<Obj>().ok()?;
    let mut tunables = pose.get("tunables").try_to::<Obj>().ok()?;
    tunables.set("reload_keys", &seq.get("gun_keys"));
    let mut props = script(if zee { ZEE_PROPS } else { AW_PROPS })?
        .call("new", &[])
        .try_to::<Model>()
        .ok()?;
    props.set_name("ReloadProps");
    props.set("on_top", &view.callable("_set_on_top").to_variant());
    if zee {
        props.set("seq", &seq.to_variant());
    } else {
        props.set("tracks", &seq.get("props"));
        if let Some(own) = own
            && let Some((relative, centre)) = seat
        {
            props.set("_own", &own.to_variant());
            props.set("_own_local", &own.get_transform().to_variant());
            props.set("_own_centre", &centre.to_variant());
            props.set(
                "_own_seat",
                &Transform3D::new(relative.basis, relative.basis * (-centre)).to_variant(),
            );
        }
    }
    holder.add_child(&props);
    view.set("_props", &props.to_variant());
    Some(())
}
pub(super) fn begin(view: &mut Obj, left: i64, magazine: i64, share: f64, seconds: f64, zee: bool) {
    let hooks = if zee { &ZEE_VIEW } else { &AW_VIEW };
    if !hooks.extends(view) || hooks.own(view) & 1 != 0 {
        if zee {
            view.call("on_reload_begin", &vslice![left, magazine, share]);
        } else {
            view.call("on_reload_begin", &vslice![left, magazine, share, seconds]);
        }
        return;
    }
    begin_stock(view, left, magazine, share, seconds, zee);
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn reload_begin(mut view: Obj, left: i64, magazine: i64, share: f64, seconds: f64, zee: bool) {
        begin_stock(&mut view, left, magazine, share, seconds, zee);
    }
    #[func]
    fn reload_style(art: Option<Obj>, zee: bool) -> StringName {
        art.map_or_else(|| name("generic"), |art| style(&art, zee))
    }
    #[func]
    fn reload_anchors(
        grip: Vector3,
        fore: Vector3,
        muzzle: Vector3,
        well: Variant,
        overrides: VarDictionary,
        to_aim: Transform3D,
        zee: bool,
    ) -> VarDictionary {
        anchors(grip, fore, muzzle, well, overrides, to_aim, zee)
    }
    #[func]
    fn reload_cues(seq: Option<Obj>) -> VarArray {
        seq.map_or_else(VarArray::new, |seq| cues(&seq))
    }
}
