//! Thermal is a screen-space effect. The white material stays on visible
//! geometry, never a second pass through walls or smoke.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::{
    ColorRect, GeometryInstance3D, IColorRect, Node, Shader, ShaderMaterial, Timer,
};
static THERMAL: Stock = Stock::new(
    "fc_thermal_hud.gd",
    &["_wanted", "_fit_glass", "_cool", "_light"],
);
static CLIENT: Stock = Stock::new("fc_client.gd", &["_scoped"]);
fn scoped(client: &mut Obj) -> bool {
    if CLIENT.own(client) != 0 {
        return client.call("_scoped", &[]).booleanize();
    }
    let Some(view) = obj(client, "view_model") else {
        return false;
    };
    #[cfg(feature = "net_history")]
    if let Some(frame) = crate::view_frame::native(&view)
        && let Ok(node) = view.clone().try_cast()
    {
        return crate::view_frame::GSSimViewModelFrame::is_scoped(frame, node);
    }
    view.has_method("is_scoped") && view.clone().call("is_scoped", &[]).booleanize()
}
fn wanted(node: &mut Obj) -> bool {
    if THERMAL.own(node) & 1 != 0 {
        return node.call("_wanted", &[]).booleanize();
    }
    let Some(mut client) = obj(node, "client") else {
        return false;
    };
    if obj(&client, "game").is_none() || !scoped(&mut client) {
        return false;
    }
    let Some(player) = obj(node, "hud")
        .and_then(|hud| player(&hud))
        .filter(crate::fc_client::figure::stock::alive)
    else {
        return false;
    };
    let Some(arsenal) = obj(&player, "arsenal") else {
        return false;
    };
    let Some(def) = crate::held_slot::current_def(&arsenal).try_to::<Obj>().ok() else {
        return false;
    };
    let id = def.instance_id().to_i64();
    if id != whole(node, "_seen_def") {
        node.set("_seen_def", &id.to_variant());
        let thermal = def
            .get("params")
            .to::<AnyDictionary>()
            .get(&StringName::from("thermal"))
            .is_some_and(|v| v.booleanize());
        node.set("_thermal", &thermal.to_variant());
    }
    flag(node, "_thermal")
}
fn fit(node: &mut Obj, control: &Gd<ColorRect>) {
    if THERMAL.own(node) & 2 != 0 {
        node.call("_fit_glass", &[]);
        return;
    }
    let size = control.get_size();
    let mut glass = Vector3::new(size.x * 0.5, size.y * 0.5, size.x.min(size.y) * 0.3);
    let mut lens = Vector2::ZERO;
    if let Some(scope) = obj(node, "hud").and_then(|hud| child(&hud, "scope")) {
        glass = crate::gs_weapon::scope_draw::circle(&scope);
        if let Some(picture) = crate::gs_weapon::scope_draw::picture(&scope) {
            lens = picture.get_size();
        }
    }
    if let Ok(mut screen) = node.get("material").try_to::<Gd<ShaderMaterial>>() {
        screen.set_shader_parameter("glass", &glass.to_variant());
    }
    if let Ok(mut hot) = node.get("_hot").try_to::<Gd<ShaderMaterial>>() {
        hot.set_shader_parameter("lens_size", &lens.to_variant());
    }
}
fn material(node: &Obj, key: &str) -> Gd<ShaderMaterial> {
    let mut shader = Shader::new_gd();
    shader.set_code(&node.get(key).stringify());
    let mut mat = ShaderMaterial::new_gd();
    mat.set_shader(&shader);
    mat
}
fn cool(node: &mut Obj) {
    let drawn = node.get("_lit");
    let hot = node.get("_hot");
    for value in drawn.to::<AnyArray>().iter_shared() {
        if let Ok(mut mesh) = value.try_to::<Gd<GeometryInstance3D>>()
            && mesh.is_instance_valid()
            && mesh.get("material_overlay") == hot
        {
            mesh.set("material_overlay", &Variant::nil());
        }
    }
    drawn.call("clear", &[]);
}
fn light(node: &mut Obj) {
    if THERMAL.own(node) & 8 != 0 {
        node.call("_light", &[]);
        return;
    }
    if obj(node, "_hot").is_none() {
        let hot = material(node, "_body_shader");
        node.set("_hot", &hot.to_variant());
    }
    cool(node);
    let Some(mut game) = obj(node, "client").and_then(|client| obj(&client, "game")) else {
        return;
    };
    let own = obj(node, "hud").and_then(|hud| player(&hud));
    let hot = node.get("_hot");
    let lit = node.get("_lit");
    for value in crate::fc_tick::who::players(&mut game)
        .to::<AnyArray>()
        .iter_shared()
    {
        let Ok(other) = value.try_to::<Obj>() else {
            continue;
        };
        if own.as_ref() == Some(&other) || !crate::fc_client::figure::stock::alive(&other) {
            continue;
        }
        let Some(body) = obj(&other, "body_mesh").and_then(|body| body.try_cast::<Node>().ok())
        else {
            continue;
        };
        for child in body
            .find_children_ex("*")
            .type_("MeshInstance3D")
            .recursive(true)
            .owned(false)
            .done()
            .iter_shared()
        {
            if child.get("material_overlay").is_nil() {
                let mut child = child;
                child.set("material_overlay", &hot);
                lit.call("append", vslice![child]);
            }
        }
    }
}
#[derive(GodotClass)]
#[class(base=ColorRect,init)]
pub struct GSSimFcThermal {
    base: Base<ColorRect>,
}
#[godot_api]
impl IColorRect for GSSimFcThermal {
    fn process(&mut self, _delta: f64) {
        let mut control = self.to_gd().upcast::<ColorRect>();
        let _free = self.base_mut();
        let mut node = control.clone().upcast::<Object>();
        let on = wanted(&mut node);
        let was = flag(&node, "_on");
        if was != on {
            node.set("_on", &on.to_variant());
            control.set_visible(on);
            if let Ok(mut timer) = node.get("_relight").try_to::<Gd<Timer>>() {
                if on {
                    timer.start();
                } else {
                    timer.stop();
                }
            }
            if !on {
                cool(&mut node);
                return;
            }
            if obj(&node, "material").is_none() {
                let screen = material(&node, "_screen_shader");
                node.set("material", &screen.to_variant());
            }
            node.call_deferred("_light", &[]);
        }
        if on {
            fit(&mut node, &control);
        }
    }
    fn exit_tree(&mut self) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        cool(&mut node);
    }
}
#[godot_api]
impl GSSimFcThermal {
    #[func(gd_self)]
    fn _light(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_light");
        light(&mut this.upcast());
    }
}
