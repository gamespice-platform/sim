//! `GSSimViewReload`: the support hand through a reload without a sequence: gs-player-char's `GSViewReload.sample`,
//! and fc-weapons' authored feed keys. It keeps nothing.

use crate::stock::Stock;
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;
static RELOAD: Stock = Stock::new(
    "gs_view_reload.gd",
    &["apply", "finish", "sample", "is_running"],
);

pub(crate) fn running(reload: &mut Obj) -> bool {
    if RELOAD.own(reload) & 8 != 0 {
        return reload.call("is_running", &[]).booleanize();
    }
    !reload.get("_home_for").is_nil()
}

fn finish(reload: &mut Obj, grip: Variant) {
    if RELOAD.own(reload) & 2 != 0 {
        reload.call("finish", &[grip]);
        return;
    }
    finish_stock(reload, grip);
}

fn finish_stock(reload: &mut Obj, grip: Variant) {
    if !grip.is_nil()
        && grip == reload.get("_home_for")
        && let Ok(mut grip) = grip.try_to::<Obj>()
    {
        grip.set("support", &reload.get("_home"));
        grip.set("support_kind", &StringName::default().to_variant());
        reload.set("_home_for", &Variant::nil());
    }
    let prop = reload.get("prop");
    if prop == reload.get("_rest_for")
        && let Ok(mut prop) = prop.try_to::<Gd<Node3D>>()
    {
        prop.set_transform(reload.get("_rest").to());
    }
    reload.set("_rest_for", &Variant::nil());
    reload.set("offset", &Vector3::ZERO.to_variant());
    reload.set("fresh", &false.to_variant());
    reload.set("holding", &false.to_variant());
}

pub(crate) fn apply(reload: &mut Obj, grip: Variant, t: f64) {
    if RELOAD.own(reload) & 1 != 0 {
        reload.call("apply", &vslice![grip, t]);
        return;
    }
    apply_stock(reload, grip, t);
}

fn apply_stock(reload: &mut Obj, grip: Variant, t: f64) {
    let Ok(mut hand) = grip.try_to::<Obj>() else {
        return;
    };
    if !(t > 0. && t < 1.) {
        finish(reload, grip);
        return;
    }
    let previous = reload.get("_home_for");
    if previous != grip {
        finish(reload, previous);
        reload.set("_home_for", &grip);
        reload.set("_home", &hand.get("support"));
    }
    let home = reload.get("_home").to::<Vector3>();
    sample_into(reload, t, home);
    hand.set("support", &reload.get("hand"));
    let kind = if reload.get("holding").booleanize() {
        "magazine"
    } else {
        ""
    };
    hand.set("support_kind", &StringName::from(kind).to_variant());
    let prop = reload.get("prop");
    if let Ok(mut node) = prop.try_to::<Gd<Node3D>>() {
        if reload.get("_rest_for") != prop {
            reload.set("_rest_for", &prop);
            reload.set("_rest", &node.get_transform().to_variant());
        }
        let mut at = reload.get("_rest").to::<Transform3D>();
        at.origin += reload.get("offset").to::<Vector3>();
        node.set_transform(at);
    }
}

use gs_sim_hold::magazine_hand::{Change, sample};
use gs_sim_hold::{keys_from_rows, sample_field};

use crate::world_hold::{gv, v3};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewReload {}

#[godot_api]
impl GSSimViewReload {
    /// `[hand, magazine offset, (fresh, holding, 0)]` at [param t] of a magazine change. [param points]: well, out
    /// direction, away, home; [param numbers]: length, line_up, line_up_at. Empty when a row is short.
    #[func]
    fn sample(
        t: f64,
        points: PackedVector3Array,
        numbers: PackedFloat64Array,
        marks: PackedFloat32Array,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimViewReload.sample");
        let (&[well, out_dir, away, home], &[length, line_up, line_up_at], Some(marks)) = (
            points.as_slice(),
            numbers.as_slice(),
            marks.as_slice().first_chunk::<6>(),
        ) else {
            return PackedVector3Array::new();
        };
        let change = Change {
            well: v3(well),
            out_dir: v3(out_dir),
            away: v3(away),
            length,
            line_up,
            line_up_at,
            marks: marks.map(f64::from),
        };
        let s = sample(&change, t, v3(home));
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let flags = Vector3::new(flag(s.fresh), flag(s.holding), 0.0);
        PackedVector3Array::from([gv(s.hand), gv(s.offset), flags])
    }

    /// The stock `GSViewReload.sample`, `apply` and `finish`: what the script's own methods call, so
    /// an override's `super` does not come back to itself.
    #[func]
    fn script_sample(mut reload: Obj, t: f64, home: Vector3) {
        crate::calls::hit("GSSimViewReload.script_sample");
        sample_stock(&mut reload, t, home);
    }

    #[func]
    fn script_apply(mut reload: Obj, grip: Variant, t: f64) {
        crate::calls::hit("GSSimViewReload.script_apply");
        apply_stock(&mut reload, grip, t);
    }

    #[func]
    fn script_finish(mut reload: Obj, grip: Variant) {
        crate::calls::hit("GSSimViewReload.script_finish");
        finish_stock(&mut reload, grip);
    }

    /// The hand's place at [param t] over [param rows], seven floats a key: time, place, turn in degrees.
    #[func]
    fn feed_hand(rows: PackedFloat64Array, t: f64) -> Vector3 {
        crate::calls::hit("GSSimViewReload.feed_hand");
        gv(sample_field(&keys_from_rows(rows.as_slice()), t, false))
    }
}

pub(crate) fn sample_into(reload: &mut Obj, t: f64, home: Vector3) {
    if RELOAD.own(reload) & 4 != 0 {
        reload.call("sample", &vslice![t, home]);
        return;
    }
    sample_stock(reload, t, home);
}

fn sample_stock(reload: &mut Obj, t: f64, home: Vector3) {
    let points = PackedVector3Array::from([
        reload.get("well").to(),
        reload.get("out_dir").to(),
        reload.get("away").to(),
        home,
    ]);
    let numbers = PackedFloat64Array::from([
        reload.get("length").to(),
        reload.get("line_up").to(),
        reload.get("line_up_at").to(),
    ]);
    let sample = GSSimViewReload::sample(t, points, numbers, reload.get("marks").to());
    if let [at, offset, flags] = sample.as_slice() {
        reload.set("hand", &at.to_variant());
        reload.set("offset", &offset.to_variant());
        reload.set("fresh", &(flags.x > 0.5).to_variant());
        reload.set("holding", &(flags.y > 0.5).to_variant());
    }
}
