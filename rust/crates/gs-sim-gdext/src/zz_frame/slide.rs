//! Slide edges and delayed aim changes affect the gun, independently of the camera.
use super::{Obj, flag, obj, sight};
use godot::classes::{Node3D, Tween, tween::TransitionType};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimZzSlideView {
    #[var]
    controller: Option<Obj>,
    sliding: bool,
    on: bool,
    model: Option<Gd<Node3D>>,
    tween: Option<Gd<Tween>>,
    watch: Option<Gd<Tween>>,
}

fn can_aim(view: &Obj) -> bool {
    static SIGHT: crate::stock::Stock =
        crate::stock::Stock::new("zee_view_model_aim.gd", &["can_aim"]);
    if !SIGHT.extends(view) || SIGHT.own(view) != 0 {
        return view.clone().call("can_aim", &[]).booleanize();
    }
    let Some(art) = obj(view, "_art") else {
        return false;
    };
    flag(&art, "aim_enabled")
        && obj(view, "ads_rules").is_none_or(|rules| {
            crate::gs_weapon::ads::rule(&rules, &art.get("id").to(), "enabled").booleanize()
        })
}

#[godot_api]
impl GSSimZzSlideView {
    #[func]
    fn landed(&self, impact: f64, mut motion: Obj) {
        if let Ok(mut native) = motion
            .get("native")
            .try_to::<Gd<crate::player_controller::view_motion::GSSimFpsViewMotion>>()
        {
            native.bind_mut().note_landing(motion, impact);
        } else {
            motion.call("note_landing", &vslice![impact]);
        }
    }

    #[func]
    fn changed(&mut self, sliding: bool, client: Obj) {
        self.slide(sliding, super::node3d(&client, "view_model"));
    }

    #[func]
    fn slide(&mut self, sliding: bool, model: Option<Gd<Node3D>>) {
        self.sliding = sliding;
        self.apply(model.clone());
        if let Some(mut watch) = self.watch.take() {
            watch.kill()
        }
        if let Some(mut gun) = model.filter(|_| sliding) {
            if let Some(mut watch) = gun.create_tween() {
                watch.set_loops();
                if let Some(mut callback) = watch.tween_callback(&self.to_gd().callable("check")) {
                    callback.set_delay(0.2);
                }
                self.watch = Some(watch);
            }
        }
    }

    #[func]
    fn check(&mut self) {
        let still = self
            .controller
            .as_ref()
            .and_then(|c| obj(c, "state"))
            .is_some_and(|s| crate::zz_survivor::is_sliding(&s));
        if !still {
            self.slide(false, self.model.clone())
        }
    }

    pub(crate) fn aim_changed(&self, model: Option<Gd<Node3D>>) {
        let Some(mut gun) = model.filter(|_| self.sliding) else {
            return;
        };
        if let Some(mut tween) = gun.create_tween() {
            let apply = self.to_gd().callable("apply").bind(&vslice![gun]);
            if let Some(mut callback) = tween.tween_callback(&apply) {
                callback.set_delay(0.05);
            }
        }
    }

    #[func]
    fn apply(&mut self, model: Option<Gd<Node3D>>) {
        let Some(mut gun) = model else { return };
        let view = gun.clone().upcast::<Object>();
        let on = self.sliding && !(sight::is_aim_held(&view) && can_aim(&view));
        if self.on == on && self.model.as_ref() == Some(&gun) {
            return;
        }
        self.on = on;
        self.model = Some(gun.clone());
        if let Some(mut old) = self.tween.take() {
            old.kill()
        }
        let Some(mut tween) = gun.create_tween() else {
            return;
        };
        tween.set_parallel();
        tween.set_trans(TransitionType::SINE);
        let (position, rotation, seconds) = if on {
            (
                Vector3::new(-0.02, -0.035, 0.0),
                Vector3::new(-0.03, 0.02, -0.28),
                0.14,
            )
        } else {
            (Vector3::ZERO, Vector3::ZERO, 0.2)
        };
        tween.tween_property(&gun, "position", &position.to_variant(), seconds);
        tween.tween_property(&gun, "rotation", &rotation.to_variant(), seconds);
        self.tween = Some(tween);
    }
}
