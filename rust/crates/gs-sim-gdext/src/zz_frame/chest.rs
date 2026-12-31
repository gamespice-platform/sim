//! A removed box leaves its last location for the opening that follows.
//! The chest and the toast own their own short-lived tweens.
use super::{GSSimZzFrame, Obj, floor, obj};
use godot::{
    classes::{
        Label, Node3D, PanelContainer, StyleBoxFlat, Time, VBoxContainer,
        tween::{EaseType, TransitionType},
    },
    prelude::*,
};

fn child(chest: &mut Gd<Node3D>, name: &str) -> Gd<Node3D> {
    chest
        .find_child_ex(name)
        .owned(false)
        .done()
        .and_then(|n| n.try_cast::<Node3D>().ok())
        .unwrap_or_else(|| {
            let mut node = Node3D::new_alloc();
            node.set_name(name);
            chest.add_child(&node);
            node
        })
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    pub(super) fn open_chest(view: Option<Gd<Node3D>>, who: Option<Gd<Node3D>>, colour: Color) {
        let (Some(mut view), Some(who)) = (view, who) else {
            return;
        };
        let facing = crate::zz_survivor::aim(&who.clone().upcast()).unwrap_or_default();
        let feet = who.get_global_position();
        let mut at = feet + Vector3::new(facing.x, 0., facing.z).normalized_or_zero();
        if view.has_meta("gone_msec")
            && Time::singleton()
                .get_ticks_msec()
                .saturating_sub(view.get_meta("gone_msec").to::<i64>() as u64)
                <= 500
        {
            let gone = view.get_meta("gone_at").to::<Vector3>();
            if feet.distance_to(gone) <= 4. {
                at = gone;
                view.remove_meta("gone_msec");
            }
        }
        let mut chest = floor::chest_model(&view.clone().upcast(), colour);
        let mut lid = child(&mut chest, "Lid");
        let mut glow = child(&mut chest, "Glow");
        glow.set_visible(false);
        view.add_child(&chest);
        chest.set_global_position(at);
        let toward = feet - at;
        if Vector2::new(toward.x, toward.z).length_squared() > 0.01 {
            let mut rotation = chest.get_rotation();
            rotation.y = (-toward.x).atan2(-toward.z);
            chest.set_rotation(rotation);
        }
        let open = Callable::from_fn("lid", move |args| {
            if !lid.is_instance_valid() || !glow.is_instance_valid() {
                return;
            }
            let value = args[0].to::<f32>();
            let mut rotation = lid.get_rotation();
            rotation.x = 112f32.to_radians() * value;
            lid.set_rotation(rotation);
            glow.set_visible(value > 0.05);
        });
        let mut tween = chest.create_tween();
        let mut method = tween.tween_method(&open, &0f64.to_variant(), &1f64.to_variant(), 0.6);
        method.set_trans(TransitionType::BACK);
        method.set_ease(EaseType::OUT);
        tween.tween_interval(1.8);
        tween.tween_property(&chest, "scale", &(Vector3::ONE * 0.01).to_variant(), 0.2);
        tween.tween_callback(&chest.callable("queue_free"));
    }

    #[func]
    pub(super) fn box_banner(mut hud: Obj, title: GString, message: GString, colour: Color) {
        if crate::zz_own::says_again(&hud, &["box_banner"]) {
            hud.call("box_banner", vslice![title, message, colour]);
            return;
        }
        let Some(mut label) = obj(&hud, "_banner").and_then(|n| n.try_cast::<Label>().ok()) else {
            return;
        };
        label.set_text(&title);
        label.add_theme_color_override("font_color", colour.lightened(0.15));
        if let Some(mut line) = obj(&hud, "_banner_line") {
            line.set("text", &message.to_variant());
        }
        hud.set("_banner_for", &4f64.to_variant());
    }

    #[func]
    pub(super) fn box_notice(mut hud: Obj, title: GString, who: GString, colour: Color) {
        if crate::zz_own::says_again(&hud, &["box_notice"]) {
            hud.call("box_notice", vslice![title, who, colour]);
            return;
        }
        let Some(mut root) =
            obj(&hud, "_root").and_then(|n| n.try_cast::<godot::classes::Node>().ok())
        else {
            return;
        };
        let toasts = if let Some(toasts) = obj(&hud, "_toasts") {
            toasts
        } else {
            let mut script = hud.get_script();
            let mut found = None;
            while let Some(s) = script {
                if let Some(value) = s.get_script_constant_map().get("ZzBoxToast") {
                    found = value.try_to::<Obj>().ok();
                    break;
                }
                script = s.get_base_script();
            }
            let Some(mut class) = found else { return };
            let Ok(toasts) = class.call("new", &[]).try_to::<Gd<VBoxContainer>>() else {
                return;
            };
            root.add_child(&toasts);
            hud.set("_toasts", &toasts.to_variant());
            toasts.upcast()
        };
        if let Ok(toasts) = toasts.try_cast::<VBoxContainer>() {
            Self::toast(toasts, title, who, colour);
        }
    }

    #[func]
    fn toast(mut toasts: Gd<VBoxContainer>, title: GString, who: GString, colour: Color) {
        if crate::zz_own::says_again(&toasts.clone().upcast(), &["make_toast"]) {
            toasts.call("make_toast", vslice![title, who, colour]);
            return;
        }
        let mut panel = PanelContainer::new_alloc();
        panel.set("mouse_filter", &2i64.to_variant());
        panel.set("size_flags_horizontal", &8i64.to_variant());
        let mut style = StyleBoxFlat::new_gd();
        style.set_bg_color(Color::from_rgba(0.04, 0.05, 0.06, 0.78));
        style.set_corner_radius_all(10);
        style.set_content_margin_all(12.);
        style.set("border_width_right", &4i64.to_variant());
        style.set_border_color(colour);
        panel.add_theme_stylebox_override("panel", &style);
        let mut rows = VBoxContainer::new_alloc();
        rows.set("mouse_filter", &2i64.to_variant());
        panel.add_child(&rows);
        for (text, size, colour) in [
            (title, 17, colour.lightened(0.15)),
            (
                GString::from(&format!("opened by {who}")),
                14,
                Color::from_rgb(0.82, 0.84, 0.86),
            ),
        ] {
            let mut label = Label::new_alloc();
            label.set_text(&text);
            label.set_horizontal_alignment(godot::global::HorizontalAlignment::RIGHT);
            label.add_theme_font_size_override("font_size", size);
            label.add_theme_color_override("font_color", colour);
            rows.add_child(&label);
        }
        toasts.add_child(&panel);
        while toasts.get_child_count() > 4 {
            let Some(mut oldest) = toasts.get_child(0) else {
                break;
            };
            toasts.remove_child(&oldest);
            oldest.queue_free();
        }
        let mut fade = panel.create_tween();
        fade.tween_interval(6.);
        fade.tween_property(&panel, "modulate:a", &0f64.to_variant(), 0.5);
        fade.tween_callback(&panel.callable("queue_free"));
    }
}
