//! Remote beams, transforms and switch sounds.
use super::nodes::GSSimFlashCrowdNode;
use crate::{
    flash_crowd::GSSimFlashCrowd,
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{classes::SpotLight3D, prelude::*};
type Obj = Gd<Object>;
static CROWD: Stock = Stock::new(
    "gs_flashlight_crowd.gd",
    &[
        "set_lit",
        "place",
        "remove",
        "retain",
        "beam_ids",
        "_origin_of",
    ],
);
fn native(crowd: &Obj) -> Option<Gd<GSSimFlashCrowd>> {
    crowd.get("_native").try_to().ok()
}
fn ids(crowd: &Obj) -> godot::builtin::AnyDictionary {
    crowd.get("_ids").to()
}
fn table(crowd: &Obj, name: &str) -> VarDictionary {
    crowd.get(name).to()
}
fn origin(crowd: &mut Obj, key: &Variant) -> Vector3 {
    if CROWD.own(crowd) & 32 != 0 {
        return crowd.call("_origin_of", vslice![*key]).to();
    }
    let fallback = table(crowd, "_origins")
        .get(key)
        .map_or(Vector3::ZERO, |v| v.to());
    if let Some(id) = ids(crowd).get(key)
        && let Some(native) = native(crowd)
    {
        return native.bind().origin_of(id.to(), fallback);
    }
    fallback
}
pub(super) fn click(node: &Obj, on: bool, at: Vector3) {
    let (Some(mut audio), Some(cfg)) = (obj(node, "_audio"), obj(node, "config")) else {
        return;
    };
    let id = StringName::from(
        &cfg.get(if on { "click_on" } else { "click_off" })
            .stringify(),
    );
    let volume = num(&cfg, "click_volume");
    if id.len() == 0 || volume <= 0. || !audio.has_method("play_at") {
        return;
    }
    if let Some(mut cat) = obj(&audio, "catalogue")
        && cat.has_method("has")
    {
        static CAT: Stock = Stock::new("gs_audio_catalogue.gd", &["has"]);
        if CAT.extends(&cat) && CAT.own(&cat) == 0 {
            if !table(&cat, "_by_id").contains_key(&id) {
                return;
            }
        } else if !cat.call("has", vslice![id]).booleanize() {
            return;
        }
    }
    let jitter = num(&cfg, "click_pitch_jitter");
    let pitch = 1. + godot::global::randf_range(-jitter, jitter);
    #[cfg(feature = "audio")]
    if let Ok(desk) = audio
        .get("play_at_desk")
        .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        desk.bind().play_at(&id, at, volume, pitch);
        return;
    }
    audio.call("play_at", vslice![id, at, volume, pitch]);
}
fn beam(cfg: &Obj) -> Gd<SpotLight3D> {
    let mut beam = SpotLight3D::new_alloc();
    beam.set_name("Beam");
    beam.set("light_volumetric_fog_energy", &0.0.to_variant());
    for (key, field) in [
        ("spot_range", "range_m"),
        ("spot_angle", "angle"),
        ("spot_angle_attenuation", "angle_attenuation"),
        ("spot_attenuation", "attenuation"),
    ] {
        beam.set(key, &cfg.get(field));
    }
    beam.set(
        "light_energy",
        &(num(cfg, "energy") * num(cfg, "remote_energy_scale")).to_variant(),
    );
    let colour =
        Color::from_html(&cfg.get("colour").stringify()).unwrap_or(Color::from_rgb(1., 0.93, 0.8));
    beam.set("light_color", &colour.to_variant());
    beam.set("shadow_enabled", &false.to_variant());
    beam.set_visible(false);
    beam
}
pub(crate) fn lit(crowd: &mut Obj, key: &Variant, on: bool) {
    if !CROWD.extends(crowd) || CROWD.own(crowd) & 1 != 0 {
        crowd.call("set_lit", vslice![*key, on]);
        return;
    }
    let mut states = table(crowd, "_lit");
    if states.get(key).is_some_and(|v| v.booleanize() != on) {
        let at = origin(crowd, key);
        click(crowd, on, at);
    }
    states.set(key, on);
    let mut native = native(crowd);
    if let Some(id) = ids(crowd).get(key)
        && let Some(n) = native.as_mut()
    {
        n.bind_mut().set_lit(id.to(), on);
    }
    let mut beams = table(crowd, "_beams");
    if !on || beams.contains_key(key) {
        return;
    }
    let Some(cfg) = obj(crowd, "config") else {
        return;
    };
    let light = beam(&cfg);
    crowd.clone().cast::<Node>().add_child(&light);
    beams.set(key, &light);
    if let Some(mut n) = native {
        let at = table(crowd, "_origins").get(key);
        let id = n.bind_mut().add(
            light,
            true,
            at.is_some(),
            at.map_or(Vector3::ZERO, |v| v.to()),
        );
        crate::any_dict::edit(ids(crowd), |rows| rows.set(key, id));
    }
    crowd.set("_left", &0.0.to_variant());
}
pub(crate) fn place(crowd: &mut Obj, key: &Variant, at: Vector3, direction: Vector3) {
    if !CROWD.extends(crowd) || CROWD.own(crowd) & 2 != 0 {
        crowd.call("place", vslice![*key, at, direction]);
        return;
    }
    table(crowd, "_origins").set(key, at);
    if let Some(id) = ids(crowd).get(key)
        && let Some(mut native) = native(crowd)
    {
        native.bind_mut().put(id.to(), at, direction);
    }
}
fn remove(crowd: &mut Obj, key: &Variant) {
    if CROWD.own(crowd) & 4 != 0 {
        crowd.call("remove", vslice![*key]);
        return;
    }
    if let Some(mut beam) = table(crowd, "_beams")
        .remove(key)
        .and_then(|v| v.try_to::<Gd<SpotLight3D>>().ok())
    {
        beam.queue_free();
    }
    if let Some(id) = crate::any_dict::edit(ids(crowd), |rows| rows.remove(key))
        && let Some(mut native) = native(crowd)
    {
        native.bind_mut().remove(id.to());
    }
    table(crowd, "_lit").remove(key);
    table(crowd, "_origins").remove(key);
}
pub(crate) fn retain(crowd: &mut Obj, keys: &VarArray) {
    if !CROWD.extends(crowd) || CROWD.own(crowd) & 8 != 0 {
        crowd.call("retain", vslice![*keys]);
        return;
    }
    for key in table(crowd, "_beams").keys_array().iter_shared() {
        if !keys.contains(&key) {
            remove(crowd, &key);
        }
    }
}
pub(crate) fn beam_ids(crowd: &mut Obj, keys: &VarArray) -> PackedInt64Array {
    if !CROWD.extends(crowd) || CROWD.own(crowd) & 16 != 0 {
        return crowd.call("beam_ids", vslice![*keys]).to();
    }
    let mut out = PackedInt64Array::new();
    if native(crowd).is_some() && !crowd.get("_places_itself").booleanize() {
        let ids = ids(crowd);
        for key in keys.iter_shared() {
            out.push(ids.get(&key).map_or(0, |v| v.to()));
        }
    }
    out
}
#[godot_api(secondary)]
impl GSSimFlashCrowdNode {
    /// `place` for many beams in one call, by `beam_ids`.
    #[func(gd_self)]
    fn place_beams(
        this: Gd<Self>,
        ids: PackedInt64Array,
        origins: PackedVector3Array,
        directions: PackedVector3Array,
    ) {
        if let Some(mut native) = native(&this.upcast()) {
            native.bind_mut().place_many(ids, origins, directions);
        }
    }
    #[func(gd_self)]
    fn place(this: Gd<Self>, key: Variant, at: Vector3, direction: Vector3) {
        let _entered = crate::stock::entered(&this, "place");
        place(&mut this.upcast(), &key, at, direction);
    }
    #[func(gd_self)]
    fn set_lit(this: Gd<Self>, key: Variant, on: bool) {
        let _entered = crate::stock::entered(&this, "set_lit");
        lit(&mut this.upcast(), &key, on);
    }
    #[func(gd_self)]
    fn remove(this: Gd<Self>, key: Variant) {
        let _entered = crate::stock::entered(&this, "remove");
        remove(&mut this.upcast(), &key);
    }
    #[func(gd_self)]
    fn retain(this: Gd<Self>, keys: VarArray) {
        let _entered = crate::stock::entered(&this, "retain");
        retain(&mut this.upcast(), &keys);
    }
    #[func(gd_self)]
    fn beam_ids(this: Gd<Self>, keys: VarArray) -> PackedInt64Array {
        let _entered = crate::stock::entered(&this, "beam_ids");
        beam_ids(&mut this.upcast(), &keys)
    }
}
