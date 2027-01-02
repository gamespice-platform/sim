//! A head stomp or utility grenade heard from the server or the local authority.
use super::GSSimFcRecoil;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Node;
use godot::prelude::*;
type Obj = Gd<Object>;
static VIEW: Stock = Stock::new(
    "fc_presentation_vars_and_frame.gd",
    &["on_stomp", "on_grenade_fx"],
);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn local_stomp(
        &self,
        _attacker: i64,
        _victim: i64,
        _strength: f64,
        at: Vector3,
        sound: StringName,
        effect: StringName,
        client: Obj,
    ) {
        stamp(&client, at, sound, effect);
    }

    #[func]
    fn stomp(&self, info: VarDictionary, client: Obj) {
        let sound = StringName::from(&info.at("sound").stringify());
        let effect = StringName::from(&info.at("effect").stringify());
        stamp(&client, info.at("point").to(), sound, effect);
    }

    #[func]
    fn stomp_effect(view: Obj, at: Vector3, sound: StringName, effect: StringName) {
        if !sound.is_empty() {
            #[cfg(feature = "remote_render")]
            super::death::positional(&view, sound, at, 1.0, 1.0);
            #[cfg(not(feature = "remote_render"))]
            if let Some(mut audio) = obj(&view, "audio") {
                audio.call("play_at", vslice![sound, at]);
            }
        }
        if !effect.is_empty()
            && let Some(mut fx) = obj(&view, "fx")
        {
            super::local::spawn(
                &mut fx,
                &effect.to_string(),
                Transform3D::new(Basis::IDENTITY, at),
            );
        }
    }

    #[func]
    fn grenade(&self, info: VarDictionary, client: Obj) {
        let Some(mut view) = obj(&client, "presentation") else {
            return;
        };
        let own = obj(&client, "player").map_or(0, |p| p.get("player_id").to::<i64>());
        if !VIEW.extends(&view) || VIEW.own(&view) & 2 != 0 {
            view.call("on_grenade_fx", vslice![info, own]);
        } else {
            Self::grenade_effect(view, info, own);
        }
    }

    #[func]
    fn grenade_effect(view: Obj, info: VarDictionary, own: i64) {
        let Some(fx) = obj(&view, "fx") else { return };
        let tree = view
            .try_cast::<Node>()
            .ok()
            .and_then(|n| n.get_tree_or_null());
        let sound = crate::fc_tick::global("AwGrenadeSound");
        crate::gs_weapon::aw_effects::grenade::show(fx, tree, &info, own, sound);
    }
}

fn stamp(client: &Obj, at: Vector3, sound: StringName, effect: StringName) {
    let Some(mut view) = obj(client, "presentation") else {
        return;
    };
    if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
        view.call("on_stomp", vslice![at, sound, effect]);
    } else {
        GSSimFcRecoil::stomp_effect(view, at, sound, effect);
    }
}
