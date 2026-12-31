use crate::stock::Stock;
use godot::classes::{AudioStream, AudioStreamPlayer3D, Node3D, Script};
use godot::prelude::*;
use godot::tools::try_load;

const SOUND: &str = "res://addons/zz_modern_weapons/view/zz_weapon_sound.gd";
static VIEW: Stock = Stock::new("zz_view_model.gd", &["_sound"]);

thread_local! {
    static CLASSES:VarDictionary = try_load::<Script>(SOUND).ok().and_then(|script|script.get_script_constant_map().get("CLASSES")).and_then(|v|v.try_to().ok()).unwrap_or_default();
}

#[cfg(feature = "weapon")]
fn stock(id: &StringName, kind: &StringName) -> Option<Gd<AudioStream>> {
    use crate::gs_weapon::sounds::stock;
    let class = CLASSES
        .with(|table| table.get(id))?
        .try_to::<StringName>()
        .ok()?;
    let class_name = class.to_string();
    let melee = matches!(class_name.as_str(), "bash" | "swing");
    let roll = godot::global::randi() as i64;
    let cue = match kind.to_string().as_str() {
        "fire" if id == &StringName::from("zz_axe") => StringName::from("swing_heavy"),
        "fire" => crate::gs_weapon::sounds::stock_mapping("FIRE", &class)?,
        "draw"
            if matches!(
                id.to_string().as_str(),
                "zz_axe" | "zz_machete" | "zz_knife"
            ) =>
        {
            "draw_blade".into()
        }
        "draw" if class_name == "throw" => "pin_pull".into(),
        "draw" if !melee => "equip".into(),
        "dry" if !melee && class_name != "throw" => "dry".into(),
        "reload" | "reload_in" if !melee && class_name != "throw" => {
            if class_name == "shotgun" {
                return stock(&"reload_shell".into(), roll);
            }
            let base = if kind == &StringName::from("reload") {
                "reload_out"
            } else {
                "reload_in"
            };
            if let Some(group) = crate::gs_weapon::sounds::stock_mapping("RELOAD_CLASS", &class) {
                let own = StringName::from(format!("{base}_{group}").as_str());
                if let Some(stream) = stock(&own, roll) {
                    return Some(stream);
                }
            }
            base.into()
        }
        _ => return None,
    };
    stock(&cue, roll)
}

pub(super) fn play(view: &mut Gd<Node3D>, kind: StringName) {
    if VIEW.own(view) != 0 {
        view.call("_sound", &vslice![kind]);
        return;
    }
    let id = view.get("weapon_id").to::<StringName>();
    let at = view
        .get("_muzzle")
        .try_to::<Gd<Node3D>>()
        .ok()
        .filter(|m| m.is_inside_tree())
        .map_or(Vector3::ZERO, |m| m.get_global_position());
    view.emit_signal("sound_requested", &vslice![kind, id, at]);
    if !view.is_instance_valid()
        || !view.get("play_builtin_sounds").booleanize()
        || !view.is_inside_tree()
    {
        return;
    }
    #[cfg(feature = "weapon")]
    let stream = stock(&id, &kind);
    #[cfg(not(feature = "weapon"))]
    let stream = try_load::<Script>(SOUND).ok().and_then(|mut script| {
        script
            .call("stream_for", &vslice![id, kind])
            .try_to::<Gd<AudioStream>>()
            .ok()
    });
    if let Some(stream) = stream
        && let Ok(mut player) = view.get("_audio").try_to::<Gd<AudioStreamPlayer3D>>()
    {
        player.set_stream(&stream);
        player.play();
    }
}
