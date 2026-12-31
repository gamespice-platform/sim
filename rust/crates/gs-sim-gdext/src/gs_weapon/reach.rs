//! Grip, fore-end and hand-fed reload positions in holder space.
use super::{measure, rig_hooks::GSSimRigHooks, zee};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
static AW: Stock = Stock::new(
    "aw_view_model.gd",
    &["_reach_for", "_build_feed_keys", "_place_hands"],
);
static ZEE: Stock = Stock::new(
    "zee_view_model.gd",
    &["_reach_for", "_build_feed_keys", "_place_hands"],
);
fn cache(zee: bool, field: &str) -> Variant {
    let path = if zee {
        "res://addons/zee_weapons/view/zee_hand_reach.gd"
    } else {
        "res://addons/fc_weapons/view/aw_hand_reach.gd"
    };
    godot::tools::try_load::<Script>(path).map_or_else(
        |_| VarDictionary::new().to_variant(),
        |script| script.get(field),
    )
}
fn mm(point: Vector3) -> Vector3 {
    (point * 1000.).round()
}
fn key(art: &Obj, holder: &Model, axis: Vector3, zee: bool) -> GString {
    let at = holder.get_transform();
    let id = art.get("id").stringify();
    let path = art.get("model_path").stringify();
    let along = art.get("fore_along").stringify();
    let key = if zee {
        format!("{id}|{path}|{at}|{axis}|{along}")
    } else {
        format!(
            "{id}|{path}|{}|{}|{axis}|{along}",
            mm(at.basis.get_scale()),
            mm(at.origin)
        )
    };
    GString::from(key.as_str())
}
struct Probe<'a> {
    art: &'a Obj,
    holder: &'a Model,
    weapon: &'a Model,
    key: GString,
    zee: bool,
    points: Option<PackedVector3Array>,
}
impl Probe<'_> {
    fn points(&mut self) -> &PackedVector3Array {
        self.points
            .get_or_insert_with(|| measure::points(self.weapon, self.holder))
    }
    fn spans(&mut self, forward: Vector3) -> VarArray {
        let cache = cache(self.zee, "_span_cache");
        if let Ok(hit) = cache.call("get", &vslice![self.key]).try_to() {
            return hit;
        }
        let fractions = varray![self.art.get("fore_along"), 0.30f64];
        let spans = measure::spans(self.points(), forward, fractions);
        cache.call("set", &vslice![self.key, spans]);
        spans
    }
    fn section(&mut self, point: Vector3, axis: Vector3, reach: f32) -> Rect2 {
        let cache = cache(false, "_width_cache");
        let key = format!("{}|{}|{}|{reach}", self.key, mm(point), mm(axis));
        if let Ok(hit) = cache.call("get", &vslice![key]).try_to() {
            return hit;
        }
        let area = section(self.points(), point, axis, reach);
        cache.call("set", &vslice![key, area]);
        area
    }
}
fn section(points: &PackedVector3Array, at: Vector3, axis: Vector3, reach: f32) -> Rect2 {
    let n = axis.normalized_or_zero();
    let mut lo = Vector2::INF;
    let mut hi = -Vector2::INF;
    for triangle in points.as_slice().chunks_exact(3) {
        let distance = [0, 1, 2].map(|i| (triangle[i] - at).dot(n));
        if distance.iter().all(|d| *d > 0.) || distance.iter().all(|d| *d < 0.) {
            continue;
        }
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (a, b) = (distance[i], distance[j]);
            if (a > 0.) == (b > 0.) || a == b {
                continue;
            }
            let p = triangle[i].lerp(triangle[j], a / (a - b));
            if p.distance_squared_to(at) > reach * reach {
                continue;
            }
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        }
    }
    if hi.x > lo.x {
        Rect2::new(lo, hi - lo)
    } else {
        Rect2::new(Vector2::INF, Vector2::ZERO)
    }
}
fn num(row: &VarDictionary, key: &str) -> f32 {
    row.at(key).to::<f64>() as f32
}
fn field(art: &Obj, name: &str) -> f32 {
    art.get(name).to::<f64>() as f32
}
fn measure(art: &Obj, weapon: Option<&Model>, holder: &Model, zee: bool) -> VarDictionary {
    let forward = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    let up = if forward.y.abs() < 0.9 {
        Vector3::UP
    } else {
        Vector3::BACK
    };
    let pose = art.get("pose").to::<StringName>();
    let mut grip = Vector3::ZERO;
    let mut fore = forward * 0.4;
    let mut aim = Vector3::INF;
    let mut grip_axis = up;
    let mut radius = 0.;
    let mut half = 0.;
    let mut fore_radius = 0.;
    let mut flank = Vector2::ZERO;
    let mut lift = f32::INFINITY;
    if let Some(weapon) = weapon {
        let bounds = zee::dress::bounds(weapon, holder);
        let mut probe = Probe {
            art,
            holder,
            weapon,
            zee,
            key: key(art, holder, forward, zee),
            points: None,
        };
        if bounds.size != Vector3::ZERO {
            half = bounds.size.x * 0.5;
            flank = Vector2::splat(half);
            let centre = bounds.center();
            let mid = centre.dot(forward);
            let span = (bounds.size * forward).abs();
            let length = span.x + span.y + span.z;
            let start = mid - length * 0.5;
            if pose == "melee" {
                grip = forward * 0.055f32.min(length * 0.3);
                let hand = if zee {
                    Vector3::ZERO
                } else {
                    art.get("hand_axis").to::<Vector3>()
                };
                grip_axis = if hand.length() > 0.001 {
                    hand.normalized()
                } else {
                    forward
                };
                radius = bounds.size.x.min(bounds.size.z) * 0.38;
            } else if pose == "thrown" {
                grip = centre;
                grip_axis = forward;
                radius = bounds.size.x.min(bounds.size.z) * if zee { 0.4 } else { 0.25 };
            } else {
                let axis = centre - forward * mid;
                grip = axis + forward * (start + length * field(art, "grip_along"));
                grip.y = bounds.position.y + bounds.size.y * field(art, "grip_up");
                fore = axis + forward * (start + length * field(art, "fore_along"));
                fore.y = bounds.position.y + bounds.size.y * field(art, "fore_up");
                let spans = probe.spans(forward);
                let under = spans.at(0).to::<VarDictionary>();
                if !under.is_empty() {
                    let low = num(&under, "low");
                    let cap = low + num(&under, "length") * 0.06;
                    aim = fore;
                    aim.y = aim.y.min(cap);
                    if !zee && pose != "pistol" && fore.y < low {
                        fore.y = (low + num(&under, "high")) * 0.5;
                        aim.y += (fore.y.min(cap) - aim.y) * 0.25;
                    }
                    fore.y = fore.y.min(cap);
                }
                let rear = spans.at(1).to::<VarDictionary>();
                if !rear.is_empty() {
                    grip.y = grip
                        .y
                        .min(num(&rear, "low") + num(&rear, "length") * 0.06 * 1.6);
                }
                grip_axis = (up + forward * 0.3).normalized_or_zero();
                radius = bounds.size.x * 0.3;
            }
        }
        let grip_socket = art.get("grip_socket").to::<Vector3>();
        let support = art.get("support_grip").to::<Vector3>();
        if grip_socket.is_finite() {
            grip = weapon.get_transform() * grip_socket;
        }
        if support.is_finite() {
            fore = weapon.get_transform() * support;
            aim = fore;
        }
        if !zee && pose != "melee" && pose != "thrown" && radius > 0.0 {
            let area = probe.section(grip, grip_axis, 0.04);
            if area.position.is_finite() {
                radius = (area.size.x * 0.5).max(0.008).min(radius);
                grip.x = area.position.x + area.size.x * 0.5;
            }
            if pose != "pistol" {
                let area = probe.section(fore, forward, 0.08);
                if area.position.is_finite() {
                    fore_radius = (area.size.x * 0.5).max(0.008).min(half);
                    flank = Vector2::new(
                        (area.position.x + area.size.x - fore.x).max(0.),
                        (fore.x - area.position.x).max(0.),
                    );
                    lift = (area.position.y + area.size.y * 0.6 - fore.y).max(0.);
                }
            }
        }
        if !zee && pose == "thrown" {
            let area = probe.section(grip, grip_axis, 0.08);
            if area.position.is_finite() {
                fore_radius = (area.size.x * 0.5).min(radius * 2.);
            }
        }
    }
    let mut row = vdict! {"grip"=>grip,"fore"=>fore,"grip_axis"=>grip_axis,"fore_axis"=>forward,"radius"=>radius};
    if !zee {
        row.set("fore_aimed", if aim.is_finite() { aim } else { fore });
        row.set("half_width", half);
        row.set("fore_radius", fore_radius);
        row.set("fore_flank", flank);
        row.set("fore_lift", lift);
    }
    row
}
fn feed(view: &Obj, art: &Obj, zee: bool) -> Variant {
    let fore = view.get("_fore_at").to::<Vector3>();
    let bolt = view.get("_bolt").to::<Vector3>();
    let back = view.get("_bolt_back").to::<Vector3>();
    let well = view.get("_well").to::<Vector3>();
    let entry = view.get("_entry").to::<Vector3>();
    let bolted = view.get("_bolted").booleanize();
    let carry = Vector3::new(0.03, 0.06, 0.);
    let far = well + Vector3::new(0., -0.26, 0.06);
    let near = entry - carry + Vector3::new(0., -0.13, 0.05);
    let count = art.get("load_count").to::<i64>().max(1);
    let span = (0.70 - 0.26) / count as f64;
    let mut keys = vec![(0., fore), (0.06, fore)];
    if bolted {
        keys.extend([(0.12, bolt), (0.20, back)]);
    }
    for i in 0..count {
        let t = 0.26 + span * i as f64;
        keys.extend([
            (t, if i == 0 { far } else { near }),
            (t + span * 0.45, entry - carry),
            (t + span * 0.82, well - carry),
        ]);
    }
    if bolted {
        keys.extend([(0.75, back), (0.82, bolt), (0.92, fore)]);
    } else {
        keys.push((0.84, fore));
    }
    keys.push((1., fore));
    if zee {
        let rows: Vec<_> = keys
            .into_iter()
            .flat_map(|(t, p)| [t, p.x as f64, p.y as f64, p.z as f64, 0., 0., 0.])
            .collect();
        PackedFloat64Array::from(rows.as_slice()).to_variant()
    } else {
        keys.into_iter()
            .map(|(t, p)| varray![t, p, Vector3::ZERO].to_variant())
            .collect::<VarArray>()
            .to_variant()
    }
}
pub(super) fn place(view: &mut Obj, zee: bool) {
    if (if zee { &ZEE } else { &AW }).own(view) & 4 != 0 {
        view.call("_place_hands", &[]);
        return;
    }
    if let Ok(node) = view.clone().try_cast::<Node3D>() {
        if zee {
            crate::zee_weapons::hands::GSSimZeeHands::place(node);
        } else {
            crate::view_hands::place_hands(node);
        }
    }
}
pub(super) fn reach(view: &mut Obj, art: &Obj, zee: bool) {
    if (if zee { &ZEE } else { &AW }).own(view) & 1 != 0 {
        view.call("_reach_for", &vslice![art]);
        return;
    }
    stock(view, art, zee)
}
fn stock(view: &mut Obj, art: &Obj, zee: bool) {
    let Ok(holder) = view.get("_holder").try_to::<Model>() else {
        return;
    };
    let aim = holder.get_transform();
    let weapon = view.get("_weapon").try_to::<Model>().ok();
    let row = measure(art, weapon.as_ref(), &holder, zee);
    if let Ok(mut arms) = view.get("_arms").try_to::<Obj>() {
        arms.call("fit_glove_to", &vslice![weapon]);
    } else if !zee
        && weapon.is_some()
        && let Ok(mut script) =
            godot::tools::try_load::<Script>("res://addons/fc_weapons/view/aw_view_arms_colour.gd")
    {
        script.call("surface_albedos", &vslice![weapon]);
    }
    let well = weapon.is_some()
        && (!art.get("magazine_path").to::<GString>().is_empty()
            || !art.get("magazine_part").to::<StringName>().is_empty());
    let offset = art.get("magazine_offset").to::<Vector3>();
    let load = art.get("load_from").to::<Vector3>();
    let bolt = art.get("bolt_at").to::<Vector3>();
    let pull = art.get("bolt_pull").to::<Vector3>();
    let feeds = well && art.get("magazine_loose").booleanize() && load.length_squared() > 0.000001;
    view.set("_has_well", &well.to_variant());
    view.set("_well", &(aim * offset).to_variant());
    view.set("_feeds", &feeds.to_variant());
    view.set("_entry", &(aim * (offset + load)).to_variant());
    view.set(
        "_bolted",
        &(feeds && pull.length_squared() > 0.000001).to_variant(),
    );
    view.set("_bolt", &(aim * bolt).to_variant());
    view.set("_bolt_back", &(aim * (bolt + pull)).to_variant());
    view.set(
        "_grip_at",
        &(aim * row.at("grip").to::<Vector3>()).to_variant(),
    );
    view.set(
        "_fore_at",
        &(aim * row.at("fore").to::<Vector3>()).to_variant(),
    );
    let hooks = if zee { &ZEE } else { &AW };
    let keys = if !feeds {
        if zee {
            PackedFloat64Array::new().to_variant()
        } else {
            VarArray::new().to_variant()
        }
    } else if hooks.own(view) & 2 != 0 {
        view.call("_build_feed_keys", &vslice![art])
    } else {
        feed(view, art, zee)
    };
    view.set("_feed_keys", &keys);
    let (grip_axis, fore_axis) = if weapon.is_none() {
        (
            Vector3::new(-0.35, 1., -0.25).normalized(),
            Vector3::new(0.35, 1., -0.25).normalized(),
        )
    } else {
        (
            (aim.basis * row.at("grip_axis").to::<Vector3>()).normalized_or_zero(),
            (aim.basis * row.at("fore_axis").to::<Vector3>()).normalized_or_zero(),
        )
    };
    view.set("_grip_axis", &grip_axis.to_variant());
    view.set("_fore_axis", &fore_axis.to_variant());
    let scale = field(art, "view_scale");
    let mut radius = num(&row, "radius") * scale;
    if !zee {
        radius = radius.max(field(art, "grip_girth"));
        view.set(
            "_fore_aimed_at",
            &(aim * row.at("fore_aimed").to::<Vector3>()).to_variant(),
        );
        view.set(
            "_fore_radius",
            &(num(&row, "fore_radius") * scale).to_variant(),
        );
        view.set(
            "_fore_flank",
            &(row.at("fore_flank").to::<Vector2>() * scale).to_variant(),
        );
        view.set("_fore_lift", &(num(&row, "fore_lift") * scale).to_variant());
    }
    view.set("_grip_radius", &radius.to_variant());
    place(view, zee);
    if zee
        && view.get("_zclip").booleanize()
        && let Ok(mut script) =
            godot::tools::try_load::<Script>("res://addons/zee_weapons/view/zee_view_zclip.gd")
    {
        script.call("apply", &vslice![view]);
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn hand_reach(mut view: Obj, art: Obj, zee: bool) {
        stock(&mut view, &art, zee)
    }
    #[func]
    fn hand_measure(art: Obj, weapon: Option<Model>, holder: Model, zee: bool) -> VarDictionary {
        measure(&art, weapon.as_ref(), &holder, zee)
    }
    #[func]
    fn hand_feed(view: Obj, art: Obj, zee: bool) -> Variant {
        feed(&view, &art, zee)
    }
    #[func]
    fn hand_section(points: PackedVector3Array, at: Vector3, axis: Vector3, reach: f64) -> Rect2 {
        section(&points, at, axis, reach as f32)
    }
    #[func]
    fn hand_span_key(art: Obj, holder: Model, axis: Vector3) -> GString {
        key(&art, &holder, axis, false)
    }
}
