//! `GSSimAirdriftKillerScreen`: the killer's own screen over a replay camera, drawn once a frame of a kill view. The
//! script builds the crosshair and label when a view starts (`_start`), frees them when it ends (`_end`) and holds the
//! weapon table (`weapons`).
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::{AnyDictionary, PackedFloat32Array};
use godot::classes::CanvasLayer;
use godot::prelude::*;

/// Aux slot of the held weapon's id hash, as the server's eyes record it.
const WEAPON: usize = 0;

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimAirdriftKillerScreen {
    base: Base<CanvasLayer>,
}

#[godot_api]
impl GSSimAirdriftKillerScreen {
    /// Draws one frame of the killer's screen; {} ends it.
    #[func]
    fn present(&mut self, view: VarDictionary) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if view.is_empty() {
            node.call("_end", &[]);
            return;
        }
        if let Some(mut own) = view
            .get("crosshair")
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
        {
            own.set("visible", &false.to_variant());
        }
        if node.get("crosshair").is_nil() {
            node.call("_start", &[]);
        }
        let behind = view.get("behind").is_some_and(|v| v.booleanize());
        node.set("visible", &(!behind).to_variant());
        if let (Ok(mut crosshair), Some(camera)) = (
            node.get("crosshair").try_to::<Gd<Object>>(),
            view.get("camera")
                .and_then(|v| v.try_to::<Gd<Object>>().ok()),
        ) {
            crosshair.set("fov_degrees", &camera.get("fov"));
        }
        let held = view
            .get("aux")
            .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
            .and_then(|aux| aux.get(WEAPON))
            .unwrap_or_default() as i64;
        if let Ok(mut label) = node.get("label").try_to::<Gd<Object>>() {
            let name = weapon_name(&node, held);
            label.set("text", &name.to_variant());
        }
    }
}

/// The display name of the weapon an aux hash names (`String(id).hash() & 0xFFFFFF`), or empty.
fn weapon_name(node: &Gd<Object>, held: i64) -> GString {
    let Ok(table) = node.get("weapons").try_to::<AnyDictionary>() else {
        return GString::new();
    };
    for (id, def) in table.iter_shared() {
        let id = id.stringify();
        if godot::global::hash(&id.to_variant()) & 0xff_ffff != held {
            continue;
        }
        let shown = def
            .try_to::<Gd<Object>>()
            .map(|def| def.get("display_name").stringify())
            .unwrap_or_default();
        return if shown.is_empty() { id } else { shown };
    }
    GString::new()
}
