//! `GSSimMapIo`: the clock of a map's input/output logic (gs-map's `GSMapIO.advance`): the tick, the views of its movers,
//! and the ordered delivery of events. Map entities still own their individual input rules.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use crate::map_movers::GSSimMapMovers;
use crate::stock::Stock;

static IO: Stock = Stock::new("gs_map_io.gd", &["advance", "_bind_views", "_views"]);

fn whole(io: &Gd<Object>, name: &str) -> i64 {
    io.get(name).try_to_relaxed().unwrap_or(0)
}

fn flag(io: &Gd<Object>, name: &str) -> bool {
    io.get(name).try_to_relaxed().unwrap_or(false)
}

/// Whether the first event of the queue (it is kept in order) is due by `now`.
fn due(io: &Gd<Object>, now: i64) -> bool {
    io.get("_queue")
        .try_to::<AnyArray>()
        .ok()
        .and_then(|queue| queue.get(0))
        .and_then(|event| event.try_to::<AnyDictionary>().ok())
        .and_then(|event| event.get("due"))
        .and_then(|due| due.try_to::<i64>().ok())
        .is_some_and(|due| due <= now)
}

/// Places the movers' models where they are now.
fn views(io: &mut Gd<Object>) {
    if IO.own(io) & 4 != 0 {
        io.call("_views", &[]);
        return;
    }
    views_stock(io);
}

fn views_stock(io: &mut Gd<Object>) {
    let animated = io
        .get("_animated")
        .try_to::<AnyArray>()
        .map_or(0, |rows| rows.len() as i64);
    if whole(io, "_viewed") != animated {
        if IO.own(io) & 2 != 0 {
            io.call("_bind_views", &[]);
        } else {
            bind_views(io);
        }
    }
    if let Ok(movers) = io.get("_mover_views").try_to::<Gd<GSSimMapMovers>>() {
        GSSimMapMovers::view(movers, io.clone());
    }
}

fn bind_views(io: &mut Gd<Object>) {
    let list = io.get("_animated");
    let count = list.try_to::<AnyArray>().map_or(0, |items| items.len());
    io.set("_viewed", &(count as i64).to_variant());
    if count == 0 {
        io.set("_mover_views", &Variant::nil());
        return;
    }
    let (Ok(entity), Ok(mover)) = (
        io.get("GSMapEntity").try_to::<Gd<godot::classes::Script>>(),
        io.get("GSMapMoverNode")
            .try_to::<Gd<godot::classes::Script>>(),
    ) else {
        return;
    };
    let mut views = io
        .get("_mover_views")
        .try_to::<Gd<GSSimMapMovers>>()
        .unwrap_or_else(|_| GSSimMapMovers::new_gd());
    views.bind_mut().set_movers(list, entity, mover);
    io.set("_mover_views", &views.to_variant());
}

/// Nothing is bound here: an event may come back into the clock.
fn stock_advance(io: &mut Gd<Object>, ticks: i64) {
    for _ in 0..ticks {
        let now = whole(io, "now") + 1;
        io.set("now", &now.to_variant());
        io.set("_tick_events", &0i64.to_variant());
        if flag(io, "authoritative") && due(io, now) {
            crate::map_queue::flush(io);
        }
        views(io);
    }
    if flag(io, "authoritative") {
        let now = io.get("now");
        io.emit_signal("settled", &[now]);
    }
}

/// Ends a tick of the volumes (`GSMapIO.settle`): what they fired without a delay runs now, and the views follow.
pub(crate) fn settle(io: &mut Gd<Object>) {
    if due(io, whole(io, "now")) {
        crate::map_queue::flush(io);
    }
    views(io);
    let now = io.get("now");
    io.emit_signal("settled", &[now]);
}

/// Moves `io` on by `ticks`; a clock of a game's own class is asked in script.
pub(crate) fn advance(io: &mut Gd<Object>, ticks: i64) {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        io.call("advance", &[ticks.to_variant()]);
        return;
    }
    stock_advance(io, ticks);
}

static BUTTONS: Stock = Stock::new("gs_map_game_ui.gd", &["feed", "release", "has_spawnflag"]);
static MAP_UI: Stock = Stock::new("gs_map_io.gd", &["active_uis", "feed_ui", "_settle"]);

pub(crate) fn active_uis(io: &mut Gd<Object>) -> Vec<Gd<Object>> {
    let stock = MAP_UI.extends(io) && MAP_UI.own(io) & 1 == 0;
    let entities = if stock {
        io.get("entities")
    } else {
        io.call("active_uis", &[])
    };
    entities
        .try_to::<AnyArray>()
        .ok()
        .into_iter()
        .flat_map(|entities| {
            entities
                .iter_shared()
                .filter_map(|entity| entity.try_to::<Gd<Object>>().ok())
                .filter(|entity| !stock || BUTTONS.extends(entity) && flag(entity, "active"))
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn feed_ui(io: &mut Gd<Object>, mut entity: Gd<Object>, buttons: VarDictionary) {
    let index = entity.get("index");
    if !MAP_UI.extends(io)
        || MAP_UI.own(io) & 6 != 0
        || !BUTTONS.extends(&entity)
        || BUTTONS.own(&entity) & 1 != 0
    {
        io.call("feed_ui", vslice![index, buttons]);
        return;
    }
    if !flag(io, "authoritative") || !flag(&entity, "active") {
        return;
    }
    feed_buttons(io, &mut entity, &buttons);
    settle(io);
}

/// The stock `GSMapGameUi.feed`: what the holder's buttons fire this tick.
fn feed_buttons(io: &mut Gd<Object>, entity: &mut Gd<Object>, buttons: &VarDictionary) {
    if !flag(entity, "active") {
        return;
    }
    let own = BUTTONS.own(entity);
    let keys = entity.get("keys").to::<VarDictionary>();
    let flags = keys
        .get("spawnflags")
        .and_then(|v| v.to_string().parse::<f64>().ok())
        .unwrap_or_default() as i64;
    let has = |entity: &mut Gd<Object>, bit: i64| {
        if own & 4 != 0 {
            entity.call("has_spawnflag", vslice![bit]).booleanize()
        } else {
            flags & bit != 0
        }
    };
    let held = |key: &str| buttons.get(key).is_some_and(|v| v.booleanize());
    let player = entity.get("player");
    if held("use") && has(entity, 128) || held("jump") && has(entity, 256) {
        if own & 2 != 0 {
            entity.call("release", vslice![*io]);
        } else {
            crate::map_actions::release(io, entity);
        }
    } else {
        let mut previous = entity.get("_held").to::<VarDictionary>();
        for (key, name) in [
            ("forward", "Forward"),
            ("back", "Back"),
            ("left", "MoveLeft"),
            ("right", "MoveRight"),
            ("attack", "Attack"),
            ("attack2", "Attack2"),
        ] {
            let down = held(key);
            if down == previous.get(key).is_some_and(|v| v.booleanize()) {
                continue;
            }
            previous.set(key, down);
            let prefix = if down { "Pressed" } else { "Unpressed" };
            crate::map_entities::output(
                io,
                entity,
                &format!("{prefix}{name}"),
                player.clone(),
                GString::new(),
            );
        }
        let axis = |positive: &str, negative: &str| {
            i32::from(held(positive)) as f32 - i32::from(held(negative)) as f32
        };
        let axes = Vector2::new(axis("right", "left"), axis("forward", "back"));
        let last = entity.get("_axes").to::<Vector2>();
        for (name, value, old) in [("XAxis", axes.x, last.x), ("YAxis", axes.y, last.y)] {
            if value != old {
                crate::map_entities::output(
                    io,
                    entity,
                    name,
                    player.clone(),
                    value.to_variant().stringify(),
                );
            }
        }
        entity.set("_axes", &axes.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimMapIo {}

#[godot_api]
impl GSSimMapIo {
    #[func]
    fn feed(&self, mut io: Gd<Object>, mut entity: Gd<Object>, held: VarDictionary) {
        crate::calls::hit("GSSimMapIo.feed");
        feed_buttons(&mut io, &mut entity, &held);
    }

    #[func]
    fn resolve(
        &self,
        io: Gd<Object>,
        target: GString,
        source: Variant,
        activator: Variant,
    ) -> VarArray {
        crate::calls::hit("GSSimMapIo.resolve");
        crate::map_queue::resolve_stock(&io, target, source, activator)
    }

    #[func]
    fn fire(
        &self,
        mut io: Gd<Object>,
        source: Gd<Object>,
        output: GString,
        actor: Variant,
        param: GString,
    ) -> i64 {
        crate::calls::hit("GSSimMapIo.fire");
        crate::map_queue::fire_stock(&mut io, source, output, actor, param)
    }

    #[func]
    fn external(
        &self,
        mut io: Gd<Object>,
        target: GString,
        input: GString,
        param: GString,
        due: i64,
        actor: Variant,
    ) {
        crate::calls::hit("GSSimMapIo.external");
        crate::map_queue::external(&mut io, target, input, param, due, actor);
    }

    #[func]
    fn schedule(
        &self,
        mut io: Gd<Object>,
        source: Gd<Object>,
        input: GString,
        param: GString,
        delay: f64,
    ) {
        crate::calls::hit("GSSimMapIo.schedule");
        crate::map_queue::schedule(&mut io, source, input, param, delay);
    }

    #[func]
    fn cancel(&self, mut io: Gd<Object>, source: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimMapIo.cancel");
        crate::map_queue::cancel(&mut io, source)
    }

    #[func]
    fn flush(&self, mut io: Gd<Object>) {
        crate::calls::hit("GSSimMapIo.flush");
        crate::map_queue::flush_stock(&mut io);
    }

    #[func]
    fn settle(&self, mut io: Gd<Object>) {
        crate::calls::hit("GSSimMapIo.settle");
        settle(&mut io);
    }

    #[func]
    fn views(&self, mut io: Gd<Object>) {
        crate::calls::hit("GSSimMapIo.views");
        views_stock(&mut io);
    }

    #[func]
    fn bind_views(&self, mut io: Gd<Object>) {
        crate::calls::hit("GSSimMapIo.bind_views");
        bind_views(&mut io);
    }

    /// Moves the clock on by `ticks` and runs every event that falls due, in (tick, order).
    #[func]
    fn advance(&self, mut io: Gd<Object>, ticks: i64) {
        crate::calls::hit("GSSimMapIo.advance");
        stock_advance(&mut io, ticks);
    }
}
