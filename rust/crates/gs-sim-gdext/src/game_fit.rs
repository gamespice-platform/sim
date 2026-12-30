//! `GSSimScreenFit`: whether a touch screen's fit (GameSpice Game's `GSGameScreenFit`) is out of date, and the safe area it
//! is made of.

use godot::classes::{DisplayServer, Window};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::stock::Stock;

type Obj = Gd<Object>;

static FIT: Stock = Stock::new("gs_game_screen_fit.gd", &["poll", "dpi", "safe_insets"]);
const POLL: u32 = 1;
const DPI: u32 = 2;
const INSETS: u32 = 4;
const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];

fn window(fit: &Obj) -> Option<Gd<Window>> {
    obj(fit, "window")?.try_cast::<Window>().ok()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimScreenFit {}

#[godot_api]
impl GSSimScreenFit {
    /// Refits [param fit] when the content scale factor, DPI or safe area changed without the window resizing. True when
    /// it refit.
    #[func(gd_self)]
    fn poll(_this: Gd<Self>, fit: Obj) -> bool {
        crate::calls::hit("GSSimScreenFit.poll");
        Self::look(fit)
    }

    /// The content scale factor and DPI [param fit] sizes its buttons for.
    #[func(gd_self)]
    fn inputs(_this: Gd<Self>, mut fit: Obj) -> Vector2 {
        crate::calls::hit("GSSimScreenFit.inputs");
        Self::scale_inputs(&mut fit)
    }

    /// The display's unsafe borders (notch, rounded corners, gesture bar) in canvas units: left, top, right, bottom, all
    /// zero when the safe area is the whole screen. Only a window that fills its screen has any.
    #[func(gd_self)]
    fn insets(_this: Gd<Self>, fit: Obj) -> VarDictionary {
        crate::calls::hit("GSSimScreenFit.insets");
        let mut out = VarDictionary::new();
        for (side, unsafe_by) in SIDES.into_iter().zip(Self::borders(&fit)) {
            out.set(side, unsafe_by);
        }
        out
    }
}

impl GSSimScreenFit {
    /// [method poll], by the fit's own class when that overrides it.
    pub(crate) fn follow(mut fit: Obj) {
        if FIT.own(&fit) & POLL != 0 {
            fit.call("poll", &[]);
        } else {
            Self::look(fit);
        }
    }

    fn look(mut fit: Obj) -> bool {
        if window(&fit).is_none() || !fit.get("plan").booleanize() {
            return false;
        }
        let inputs = Self::scale_inputs(&mut fit);
        let was = fit.get("_inputs").try_to::<Vector2>().ok();
        if was == Some(inputs) && Self::same_borders(&mut fit) {
            return false;
        }
        fit.call("refit", &[]);
        true
    }

    fn same_borders(fit: &mut Obj) -> bool {
        let seen = fit.get("_safe_seen");
        if FIT.own(fit) & INSETS != 0 {
            return fit.call("safe_insets", &[]) == seen;
        }
        let Ok(seen) = seen.try_to::<VarDictionary>() else {
            return false;
        };
        let now = Self::borders(fit);
        (0..4).all(|i| seen.get(SIDES[i]).is_some_and(|was| float(&was) == now[i]))
    }

    fn scale_inputs(fit: &mut Obj) -> Vector2 {
        let window = window(fit);
        let dpi = if FIT.own(fit) & DPI != 0 {
            float(&fit.call("dpi", &[]))
        } else {
            let set = num(fit, "dpi_override");
            if set > 0.0 {
                set
            } else {
                let screen = window.as_ref().map_or(-1, |w| w.get_current_screen());
                let display = DisplayServer::singleton();
                f64::from(display.screen_get_dpi_ex().screen(screen).done())
            }
        };
        let factor = window.map_or(1.0, |w| w.get_content_scale_factor());
        Vector2::new(factor, dpi as f32)
    }

    fn borders(fit: &Obj) -> [f64; 4] {
        let none = [0.0; 4];
        let Some(window) = window(fit) else {
            return none;
        };
        let plan = fit.get("plan").try_to::<VarDictionary>();
        let Some(stretch) = plan.ok().and_then(|plan| plan.get("stretch")) else {
            return none;
        };
        let read = |name: &str| fit.get(name).try_to::<Vector2>().unwrap_or(Vector2::ZERO);
        let forced = read("size_override");
        let real = window.get_size();
        let px = if forced == Vector2::ZERO {
            Vector2::new(real.x as f32, real.y as f32)
        } else {
            forced
        };
        let mut safe = fit
            .get("safe_area_override")
            .try_to::<Rect2i>()
            .unwrap_or_default();
        if safe.size == Vector2i::ZERO {
            let display = DisplayServer::singleton();
            let screen = window.get_current_screen();
            let whole = display.screen_get_size_ex().screen(screen).done();
            if forced != Vector2::ZERO || whole != real {
                return none;
            }
            safe = display.get_display_safe_area();
        }
        if safe.size == Vector2i::ZERO {
            return none;
        }
        let factor = f64::from(window.get_content_scale_factor());
        let per_unit = float(&stretch) * if factor > 0.0 { factor } else { 1.0 };
        let end = safe.end();
        [
            f64::from(safe.position.x).max(0.0) / per_unit,
            f64::from(safe.position.y).max(0.0) / per_unit,
            (f64::from(px.x) - f64::from(end.x)).max(0.0) / per_unit,
            (f64::from(px.y) - f64::from(end.y)).max(0.0) / per_unit,
        ]
    }
}
