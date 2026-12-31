//! HUD value polling, the stat bar's eased fill and native game HUD frames.
mod ballot;
mod chat;
mod crosshair;
mod feed;
mod stack;
use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::classes::{Control, Engine, IControl};
use godot::prelude::*;
type Obj = Gd<Object>;
static BAR: Stock = Stock::new("gs_stat_bar.gd", &["_on_value"]);
static WIDGET: Stock = Stock::new("gs_hud_widget.gd", &["_commit", "refresh", "_on_value"]);
#[cfg(all(feature = "hunger", feature = "net_bits", feature = "motor2d"))]
static HUNGRY: Stock = Stock::new("hungry_hud.gd", &["_mass_value", "_mass_limit"]);

pub(crate) fn read(source: &Callable) -> Variant {
    #[cfg(all(
        feature = "figure",
        feature = "motor",
        feature = "present",
        feature = "world_hold"
    ))]
    if let Some(hud) = source.object()
        && let Some(method) = source.method_name()
        && let Some(value) = crate::fc_hud::source(&hud, &method)
    {
        return value;
    }
    #[cfg(all(feature = "hunger", feature = "net_bits", feature = "motor2d"))]
    if let Some(hud) = source.object().filter(|host| HUNGRY.extends(host))
        && let Some(method) = source.method_name()
    {
        let own = HUNGRY.own(&hud);
        if method == "_mass_value" && own & 1 == 0 {
            return crate::gs_net::hungry::hud::mass_value(&hud).to_variant();
        }
        if method == "_mass_limit" && own & 2 == 0 {
            return obj(&hud, "world")
                .and_then(|world| obj(&world, "preset"))
                .map_or(2400., |preset| num(&preset, "win_mass"))
                .to_variant();
        }
    }
    if source.method_name() == Some(StringName::from("_stamina_value"))
        && let Some(hud) = source.object()
    {
        static HUD: Stock = Stock::new("zz_hud.gd", &["_stamina_value"]);
        if HUD.extends(&hud) && HUD.own(&hud) == 0 {
            return hud.get("_stamina_pct");
        }
    }
    source.call(&[])
}
fn same(a: &Variant, b: &Variant) -> bool {
    if a.get_type() != b.get_type() {
        return false;
    }
    if a.get_type() == godot::builtin::VariantType::FLOAT
        && let (Ok(a), Ok(b)) = (a.try_to::<f64>(), b.try_to::<f64>())
    {
        return godot::global::is_equal_approx(a, b);
    }
    a == b
}
pub(crate) fn commit(widget: &mut Gd<Control>, value: Variant) {
    if WIDGET.own(widget) & 1 != 0 {
        widget.call("_commit", &[value]);
        return;
    }
    widget.set("value", &value);
    widget.set("_has_value", &true.to_variant());
    widget.set("_accumulator", &0.0f64.to_variant());
    if BAR.extends(widget) && BAR.own(widget) == 0 {
        let target = crate::game_frame::float(&value);
        let limit = widget
            .get("max_source")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid)
            .map_or_else(
                || num(widget.upcast_ref(), "max_value"),
                |source| crate::game_frame::float(&read(&source)),
            );
        widget.set("_target", &target.to_variant());
        widget.set("_max", &limit.max(0.0001).to_variant());
        if num(widget.upcast_ref(), "ease_sec") <= 0. {
            widget.set("_shown", &target.to_variant());
        }
        widget.queue_redraw();
    } else if crosshair::CROSS.extends(widget) && crosshair::CROSS.own(widget) & 1 == 0 {
        crosshair::value(widget, &value);
    } else if !WIDGET.extends(widget) || WIDGET.own(widget) & 4 != 0 {
        widget.call("_on_value", std::slice::from_ref(&value));
    }
    widget.emit_signal("refreshed", &[value]);
}
fn poll(widget: &mut Gd<Control>, delta: f64) {
    if Engine::singleton().is_editor_hint() {
        return;
    }
    let Ok(source) = widget.get("source").try_to::<Callable>() else {
        return;
    };
    if !source.is_valid() {
        return;
    }
    if flag(widget.upcast_ref(), "refresh_on_change") {
        let value = read(&source);
        if !flag(widget.upcast_ref(), "_has_value") || !same(&value, &widget.get("value")) {
            commit(widget, value);
            return;
        }
    }
    let rate = num(widget.upcast_ref(), "refresh_rate");
    if rate <= 0. {
        return;
    }
    let elapsed = num(widget.upcast_ref(), "_accumulator") + delta;
    if elapsed < 1. / rate {
        widget.set("_accumulator", &elapsed.to_variant());
        return;
    }
    if WIDGET.own(widget) & 2 != 0 {
        widget.set("_accumulator", &0.0f64.to_variant());
        widget.call("refresh", &[]);
    } else {
        commit(widget, read(&source));
    }
}
fn bar(widget: &mut Gd<Control>, delta: f64) {
    let shown = num(widget.upcast_ref(), "_shown");
    let target = num(widget.upcast_ref(), "_target");
    if godot::global::is_equal_approx(shown, target) {
        return;
    }
    let ease = num(widget.upcast_ref(), "ease_sec");
    let next = if ease <= 0. {
        target
    } else {
        shown + (target - shown) * (delta / ease).clamp(0., 1.)
    };
    let value = if (target - next).abs() < 0.01 {
        target
    } else {
        next
    };
    widget.set("_shown", &value.to_variant());
    widget.queue_redraw();
}
#[derive(GodotClass)]
#[class(base=Control,init,tool)]
pub struct GSSimHudWidgetNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudWidgetNode {
    fn process(&mut self, delta: f64) {
        let mut widget = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        poll(&mut widget, delta);
        if BAR.extends(&widget) {
            bar(&mut widget, delta);
        } else if crosshair::CROSS.extends(&widget) {
            crosshair::frame(&mut widget, delta);
        }
    }

    fn draw(&mut self) {
        let mut widget = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if crosshair::CROSS.extends(&widget) {
            crosshair::draw(&mut widget);
        }
    }
}
#[godot_api]
impl GSSimHudWidgetNode {
    #[func]
    fn _source_alive(&self, source: Callable) -> bool {
        read(&source).booleanize()
    }
    #[func(gd_self)]
    fn _cross_value(this: Gd<Self>, value: Variant) {
        crosshair::value(&mut this.upcast(), &value);
    }
    #[func(gd_self)]
    fn _cross_aim(this: Gd<Self>, delta: f64) {
        crosshair::aim(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _cross_ease(this: Gd<Self>, delta: f64) {
        crosshair::ease(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_widget(this: Gd<Self>, delta: f64) {
        poll(&mut this.upcast(), delta);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init,tool)]
pub struct GSSimHudNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudNode {
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut widget = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if ballot::BALLOT.extends(&widget) {
            ballot::input(&mut widget, event);
        } else if chat::CHAT.extends(&widget) {
            chat::input(&mut widget, event);
        } else if !Engine::singleton().is_editor_hint() && stack::STACK.extends(&widget) {
            stack::input(&mut widget, event);
        }
    }

    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut widget = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if chat::CHAT.extends(&widget) {
            chat::unhandled(&mut widget, event);
        } else if stack::STACK.extends(&widget) {
            stack::unhandled(&mut widget, event);
        }
    }

    fn process(&mut self, _delta: f64) {
        let mut widget = self.to_gd().upcast::<Control>();
        if ballot::BALLOT.extends(&widget) {
            let _free = self.base_mut();
            ballot::frame(&mut widget, _delta);
            return;
        }
        if chat::CHAT.extends(&widget) {
            let _free = self.base_mut();
            chat::frame(&mut widget);
            return;
        }
        if feed::FEED.extends(&widget) {
            let _free = self.base_mut();
            if !Engine::singleton().is_editor_hint() {
                feed::frame(&mut widget);
            }
            return;
        }
        #[cfg(all(
            feature = "figure",
            feature = "motor",
            feature = "present",
            feature = "world_hold"
        ))]
        {
            let hud = self.to_gd().upcast::<Control>();
            if !Engine::singleton().is_editor_hint() && crate::fc_hud::HUD.extends(&hud) {
                let _free = self.base_mut();
                crate::fc_hud::frame(hud, _delta);
                return;
            }
        }
        #[cfg(all(feature = "hunger", feature = "net_bits", feature = "motor2d"))]
        {
            let hud = self.to_gd().upcast::<Control>();
            let _free = self.base_mut();
            if !Engine::singleton().is_editor_hint() && HUNGRY.extends(&hud) {
                crate::gs_net::hungry::hud::frame(hud, _delta);
            }
        }
    }
}

#[godot_api]
impl GSSimHudNode {
    #[func(gd_self)]
    fn _expire_feed(this: Gd<Self>, now: i64) -> i64 {
        feed::expire(&mut this.upcast(), now)
    }
}
