//! Aiming affects the HUD, scope and the second camera in the same frame.
use super::{GSSimZzFrame, Obj, flag, int, num, obj, sight};
use crate::stock::Stock;
use godot::{
    classes::{AudioEffectLowPassFilter, AudioServer, Camera3D, Control},
    prelude::*,
};

static HUD: Stock = Stock::new(
    "zz_hud_aim.gd",
    &["follow_hands", "set_aim", "crosshair_opacity"],
);
static VIEW: Stock = Stock::new("zee_view_model_hands.gd", &["aim_fraction"]);
static CROSSHAIR: Stock = Stock::new("gs_crosshair.gd", &["set_aim"]);
static SCOPE: Stock = Stock::new("zee_scope_overlay.gd", &["follow", "bind_camera"]);
static CLIENT: Stock = Stock::new("zz_client.gd", &["_muffle"]);

pub(super) fn muffle(client: &mut Obj, under: bool) {
    if !CLIENT.extends(client) || CLIENT.own(client) != 0 {
        client.call("_muffle", vslice![under]);
        return;
    }
    filter(client, under);
}

fn filter(client: &mut Obj, under: bool) {
    let mut server = AudioServer::singleton();
    let bus = server.get_bus_index("SFX");
    if bus < 0 {
        return;
    }
    let slot = int(client, "_muffler_slot") as i32;
    if under && slot < 0 {
        let mut effect = AudioEffectLowPassFilter::new_gd();
        effect.set_cutoff(900.);
        server.add_bus_effect(bus, &effect);
        client.set(
            "_muffler_slot",
            &(server.get_bus_effect_count(bus) - 1).to_variant(),
        );
    } else if !under && slot >= 0 {
        server.remove_bus_effect(bus, slot);
        client.set("_muffler_slot", &(-1i64).to_variant());
    }
}

fn aim(hud: &mut Obj, fraction: f64, scoped: bool) {
    let value = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    hud.set("aim_fraction", &value.to_variant());
    hud.set("_scoped", &scoped.to_variant());
    if let Some(mut scope) = obj(hud, "scope") {
        scope.set("fraction", &(if scoped { value } else { 0. }).to_variant());
    }
    let Some(mut crosshair) = obj(hud, "_crosshair") else {
        return;
    };
    if crosshair.has_method("set_aim") {
        if CROSSHAIR.extends(&crosshair) && CROSSHAIR.own(&crosshair) == 0 {
            crosshair.set("_aim", &value.to_variant());
        } else {
            crosshair.call("set_aim", vslice![value]);
        }
        crosshair.set("suppressed", &scoped.to_variant());
    } else if let Ok(mut dot) = crosshair.try_cast::<Control>() {
        let mut colour = dot.get_modulate();
        let t = (value * 2.).min(1.);
        colour.a = if scoped {
            0.
        } else if !flag(hud, "_fades") {
            1.
        } else {
            (1. - t * t * (3. - 2. * t)) as f32
        };
        dot.set_modulate(colour);
    }
}

pub(crate) fn scope_view(scope: &mut Obj, view: &Obj, camera: Option<&Gd<Camera3D>>) {
    if !SCOPE.extends(scope) || SCOPE.own(scope) != 0 {
        scope.call("follow", vslice![*view]);
        if let Some(camera) = camera
            && view.has_method("view_fov_scale")
            && scope.has_method("bind_camera")
            && int(scope, "mode") == 1
        {
            let layer = int(view, "view_layer");
            scope.call(
                "bind_camera",
                vslice![*camera, if layer > 0 { 1i64 << (layer - 1) } else { 0 }],
            );
        }
        return;
    }
    let mut saved = scope.get("_own_style").to::<VarDictionary>();
    let style = sight::scope(view)
        .map(|(style, ..)| style)
        .unwrap_or_else(|| view.clone().call("scope_style", &[]));
    let style = crate::any_dict::element(&style);
    for (key, _) in style.iter_shared() {
        if key.get_type() != VariantType::STRING || saved.contains_key(&key) {
            continue;
        }
        let name = key.to_string();
        let properties = scope.get_property_list();
        if properties
            .iter_shared()
            .any(|field| field.at("name").to_string() == name)
        {
            saved.set(&key, &scope.get(name.as_str()));
        }
    }
    for (key, value) in saved.iter_shared() {
        scope.set(key.to_string().as_str(), &value);
    }
    crate::gs_weapon::scope_lens::follow(scope.clone(), view.clone());
    if let Some(source) =
        obj(scope, "_source").and_then(|camera| camera.try_cast::<Camera3D>().ok())
        && let Ok(control) = scope.clone().try_cast::<Control>()
    {
        let size = control.get_size();
        if size.y > 0. {
            let share = f64::from(size.x.min(size.y) / size.y)
                * num(scope, "lens_circle")
                * num(scope, "lens_scale");
            let fov = f64::from(source.get_fov());
            let zoom = sight::aim_fov_scale(view);
            let result = if fov <= 0. || fov >= 179. {
                zoom
            } else {
                let half = (fov.to_radians() * 0.5).tan() * zoom * share;
                (2. * half.atan()).to_degrees() / fov
            };
            scope.set("lens_zoom", &result.to_variant());
        }
    }
    if let Some(camera) = camera
        && view.has_method("view_fov_scale")
        && int(scope, "mode") == 1
    {
        let layer = int(view, "view_layer");
        let mask = if layer > 0 { 1i64 << (layer - 1) } else { 0 };
        scope.set("_source", &camera.to_variant());
        scope.set("_hide_mask", &mask.to_variant());
    }
}

fn follow_stock(hud: &mut Obj, view: Option<Obj>, camera: Option<&Gd<Camera3D>>) {
    let fraction = view.as_ref().map_or(0., |view| {
        if VIEW.extends(view) && VIEW.own(view) == 0 {
            num(view, "_aim_fraction")
        } else {
            view.clone().call("aim_fraction", &[]).to()
        }
    });
    let scoped = view.as_ref().is_some_and(|view| sight::fraction(view) > 0.);
    if HUD.own(hud) & 6 != 0 {
        hud.call("set_aim", vslice![fraction, scoped]);
    } else {
        aim(hud, fraction, scoped);
    }
    if let (Some(mut scope), Some(view)) = (obj(hud, "scope"), view) {
        scope_view(&mut scope, &view, camera);
    }
}

pub(super) fn follow(hud: &mut Obj, view: Option<Obj>, camera: &Gd<Camera3D>) {
    if !HUD.extends(hud) || HUD.own(hud) & 1 != 0 {
        hud.call("follow_hands", vslice![view, *camera]);
        return;
    }
    follow_stock(hud, view, Some(camera));
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn follow_hands(mut hud: Obj, view: Option<Obj>, camera: Option<Gd<Camera3D>>) {
        follow_stock(&mut hud, view, camera.as_ref());
    }
    #[func]
    fn muffle(mut client: Obj, under: bool) {
        filter(&mut client, under);
    }
}
