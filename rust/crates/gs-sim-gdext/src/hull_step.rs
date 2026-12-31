//! One player's move against the hulls it saw: `game.step_against_view` and `GSPlayerHullView.around` without a call into
//! script. A hull view whose class has its own `begin_view` or `end_view` is still asked.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::hull_view::GSSimHullView;
use crate::names::read_dict;
use crate::stock::Stock;

type Obj = Gd<Object>;

static VIEW: Stock = Stock::new(
    "gs_player_hull_view.gd",
    &["begin_view", "end_view", "_rewind"],
);

/// `work` with the others of `game` where player `id` drew them, when its body rules ask for it.
pub(crate) fn against(game: &Obj, id: &Variant, tick: i64, work: impl FnOnce()) {
    match obj(game, "hull_view").and_then(|kept| obj(&kept, "view")) {
        Some(view) => {
            let bodies = read_dict(game, &"players".into());
            around(&view, &obj(game, "body_rules"), id, bodies, tick, work);
        }
        None => work(),
    }
}

/// `work` between `view`'s `begin_view` and `end_view`.
pub(crate) fn around(
    view: &Obj,
    rules: &Option<Obj>,
    mover: &Variant,
    bodies: AnyDictionary,
    tick: i64,
    work: impl FnOnce(),
) {
    let on = |name: &str| rules.as_ref().is_some_and(|r| r.get(name).booleanize());
    if !on("solid") || !on("unlag") {
        work();
        return;
    }
    let stock = VIEW.extends(view) && VIEW.own(view) == 0;
    // Made by the script at its first view.
    let native = view.get("_native").try_to::<Gd<GSSimHullView>>().ok();
    if let Some(mut native) = native.filter(|_| stock)
        && let Ok(owner) = view.clone().try_cast::<RefCounted>()
    {
        let feet = Variant::nil();
        GSSimHullView::rewind_view(native.clone(), owner, mover.clone(), bodies, tick, feet);
        work();
        native.bind_mut().restore();
        return;
    }
    let mut view = view.clone();
    let args = [
        rules.to_variant(),
        mover.clone(),
        bodies.to_variant(),
        tick.to_variant(),
    ];
    view.call("begin_view", &args);
    work();
    view.call("end_view", &[]);
}
