//! The fallback waits for a camera in the game itself, or a bounded time without one.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::INode;
static COVER: Stock = Stock::new("tmc_game_cover.gd", &["has_camera_in"]);
#[derive(GodotClass)]
#[class(init,base=Node)]
pub struct GSSimTmcGameCover {
    base: Base<Node>,
}
fn camera(host: &Gd<Node>, game: &Gd<Node>) -> bool {
    if !host.is_inside_tree() {
        return false;
    }
    let Some(vp) = host.get_viewport() else {
        return false;
    };
    vp.get_camera_3d()
        .is_some_and(|camera| game.is_ancestor_of(&camera))
        || vp
            .get_camera_2d()
            .is_some_and(|camera| game.is_ancestor_of(&camera))
}
#[godot_api]
impl INode for GSSimTmcGameCover {
    fn physics_process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let mut rows = host.get("_fallback").to::<VarDictionary>();
        if rows.is_empty() {
            return;
        }
        let custom = COVER.own(&host) != 0;
        let now = Time::singleton().get_ticks_msec() as i64;
        for id in rows.keys_array().iter_shared() {
            let Some(mut row) = rows.get(&id).and_then(|v| v.try_to::<VarDictionary>().ok()) else {
                continue;
            };
            let game = row
                .get("game")
                .and_then(|v| v.try_to::<Gd<Node>>().ok())
                .filter(Gd::is_instance_valid);
            let Some(game) = game else {
                rows.remove(&id);
                if rows.is_empty()
                    && host.get("_gates").to::<VarDictionary>().is_empty()
                    && let Some(mut loading) = obj(&host.clone().upcast(), "loading")
                {
                    loading.call("end", vslice![StringName::from("warm")]);
                }
                continue;
            };
            let visible = if custom {
                host.call("has_camera_in", vslice![game]).booleanize()
            } else {
                camera(&host, &game)
            };
            let frames = row.at("settled").to::<i64>() + i64::from(visible);
            if visible {
                row.set("settled", frames);
            }
            if frames >= 10 || now - row.at("since").to::<i64>() > 5000 {
                rows.remove(&id);
                host.call_deferred("_warm_up", vslice![game, true]);
            }
        }
    }
}
#[godot_api]
impl GSSimTmcGameCover {
    #[func(gd_self)]
    fn has_camera_in(this: Gd<Self>, game: Gd<Node>) -> bool {
        camera(&this.upcast(), &game)
    }
}
