//! Hungario's visible arena, food, hunters, riders and beacon layers.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, flag, monster, monsters, num, obj, whole};
use crate::hunger_canvas::GSSimHungerCanvas;
use crate::hunger_level::GSSimHungerLevel;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Camera2D, CanvasItem, Engine, INode2D, Node2D};
use godot::prelude::*;
static RENDER: Stock = Stock::new(
    "hungry_renderer.gd",
    &[
        "present_beacons",
        "_on_pinged",
        "_view",
        "_visible",
        "_draw_ground",
        "_draw_layout",
        "_draw_field",
        "_draw_hazards",
        "_draw_hunters",
        "_draw_projectiles",
        "_draw_monsters",
        "_draw_beacons",
        "_on_rider_changed",
    ],
);
static GRID: Stock = Stock::new("gs_2d_grid.gd", &["query_rect"]);
static HUNTERS: Stock = Stock::new("hungry_hunters.gd", &["hunters"]);
static HAZARDS: Stock = Stock::new("hungry_hazards.gd", &["placements"]);
fn visible(node: &Obj, arena: &Obj) -> Rect2 {
    if RENDER.own(node) & 8 != 0 {
        return node.clone().call("_visible", &[]).to();
    }
    let Ok(camera) = node.get("camera").try_to::<Gd<Camera2D>>() else {
        return arena.get("bounds").to();
    };
    let Ok(renderer) = node.clone().try_cast::<Node2D>() else {
        return arena.get("bounds").to();
    };
    let zoom = camera.get_zoom();
    let scale = Vector2::new(zoom.x.abs().max(0.001), zoom.y.abs().max(0.001));
    let half = renderer.get_viewport_rect().size * 0.5 / scale;
    Rect2::new(camera.get_global_position() - half, half * 2.)
}
fn beacons(node: &mut Obj, delta: f64) -> i64 {
    let Some(world) = obj(node, "world") else {
        return 0;
    };
    let Ok(canvas) = node.get("_canvas").try_to::<Gd<GSSimHungerCanvas>>() else {
        return 0;
    };
    let pinged = canvas
        .bind()
        .beacons_advance(monsters(&world), node.get("_beacons").to(), delta);
    if !pinged.is_empty() && RENDER.own(node) & 2 != 0 {
        node.call("_on_pinged", vslice![pinged]);
    } else {
        for &id in pinged.as_slice() {
            if let Some(monster) = monster(&world, id) {
                node.emit_signal(
                    "beacon_pulsed",
                    vslice![id, super::client::centre(&monster)],
                );
            }
        }
    }
    pinged.len() as i64
}
fn field(
    node: &Obj,
    world: &Obj,
    arena: &Obj,
    canvas: &Gd<GSSimHungerCanvas>,
    item: &Gd<CanvasItem>,
    view: Rect2,
) {
    let (Some(field), Some(mut grid)) = (obj(world, "field"), obj(arena, "grid")) else {
        return;
    };
    let ids = if GRID.extends(&grid)
        && GRID.own(&grid) == 0
        && let Ok(mut native) = grid.get("_sim").try_to::<Gd<crate::grid2d::GSSimGrid2D>>()
    {
        native.bind_mut().query_rect(view, 0)
    } else {
        let list = grid.call("query_rect", vslice![view]).to::<Array<i64>>();
        PackedInt64Array::from(list.iter_shared().collect::<Vec<_>>())
    };
    if let Some(food) = obj(&field, "food") {
        let colours = node.get("food_colours").to::<Array<Color>>();
        GSSimHungerLevel::new_gd().bind().draw_scatter(
            item.get_canvas_item(),
            ids.clone(),
            whole(&food, "seed_value"),
            food.get("bounds").to(),
            num(&food, "margin"),
            PackedFloat64Array::from(&[0.58, 0.84, 0.96, 1.0][..]),
            PackedFloat64Array::from(&[5., 8., 12., 17.][..]),
            PackedColorArray::from(colours.iter_shared().collect::<Vec<_>>()),
        );
    }
    canvas.bind().field_items(
        item.clone(),
        field,
        ids,
        node.get("_item_radii").to(),
        node.get("_item_colours").to(),
    );
}
fn draw(mut node: Obj, item: Gd<CanvasItem>) {
    let Some(world) = obj(&node, "world") else {
        return;
    };
    let Some(arena) = obj(&world, "arena") else {
        return;
    };
    let Ok(canvas) = node.get("_canvas").try_to::<Gd<GSSimHungerCanvas>>() else {
        return;
    };
    let own = RENDER.own(&node);
    let screen = visible(&node, &arena);
    let view = if own & 4 != 0 {
        node.call("_view", &[]).to()
    } else if obj(&node, "camera").is_some() {
        screen.grow(120.)
    } else {
        screen
    };
    let alpha = super::camera::alpha(&node);
    node.set("_alpha", &alpha.to_variant());
    let me = whole(&node, "local_player_id");
    let ratio = obj(&world, "tunables")
        .and_then(|t| obj(&t, "mass_rules"))
        .map_or(0., |rules| num(&rules, "eat_ratio"));
    let all = monsters(&world);
    let camera = node.get("camera").try_to::<Gd<Camera2D>>().ok();
    if own & 16 != 0 {
        node.call("_draw_ground", vslice![canvas, view]);
    } else {
        canvas.bind().ground(
            item.clone(),
            view,
            arena.get("bounds").to(),
            camera
                .as_ref()
                .map_or(Vector2::ZERO, |cam| cam.get_global_position()),
            node.get("_ground_colours").to(),
        );
    }
    if own & 32 != 0 {
        node.call("_draw_layout", vslice![canvas, view]);
    } else if let Some(layout) = obj(&world, "layout") {
        canvas.bind().layout(
            item.clone(),
            view,
            layout.get("blocks").to(),
            node.get("rock").to(),
            node.get("rock_rim").to(),
        );
    }
    if own & 64 != 0 {
        node.call("_draw_field", vslice![canvas, view]);
    } else {
        field(&node, &world, &arena, &canvas, &item, view);
    }
    if own & 128 != 0 {
        node.call("_draw_hazards", vslice![canvas, view]);
    } else if let Some(mut hazards) = obj(&node, "hazards") {
        let places = if HAZARDS.own(&hazards) == 0 {
            hazards.get("_placements")
        } else {
            hazards.call("placements", &[])
        };
        canvas.bind().hazards(item.clone(), view, places.to());
    }
    if own & 256 != 0 {
        node.call("_draw_hunters", vslice![canvas, view]);
    } else if let Some(mut hunters) = obj(&node, "hunters") {
        let rows = if HUNTERS.own(&hunters) == 0 {
            hunters.get("_hunters")
        } else {
            hunters.call("hunters", &[])
        };
        let mass = monster(&world, me)
            .filter(|monster| flag(monster, "alive"))
            .map_or(0., |monster| super::mass(&monster));
        canvas.bind().hunters(
            item.clone(),
            view,
            rows.to(),
            node.get("_hunter_masses").to(),
            mass,
            ratio,
            node.get("_ring_colours").to(),
        );
    }
    if own & 512 != 0 {
        node.call("_draw_projectiles", vslice![canvas]);
    } else {
        canvas.bind().projectiles(
            item.clone(),
            world.clone(),
            node.get("_item_tints").to(),
            900.,
            13.,
        );
    }
    if own & 1024 != 0 {
        node.call("_draw_monsters", vslice![canvas, view]);
    } else {
        let colours = if flag(&node, "show_threat") {
            node.get("_ring_colours").to()
        } else {
            PackedColorArray::new()
        };
        let font = if flag(&node, "show_names") {
            node.get("_font").try_to().ok()
        } else {
            None
        };
        let places = canvas.bind().monsters(
            item.clone(),
            view,
            all.clone(),
            me,
            alpha,
            flag(&node, "all_simulated_here"),
            ratio,
            colours,
            font,
        );
        let changes = canvas
            .bind()
            .riders(all.clone(), places.clone(), node.get("_riders").to());
        for &row in changes.as_slice() {
            let i = row as usize;
            let p = places.as_slice();
            if let Some(monster) = all.get(p[i] as usize) {
                let avatar = monster.try_to::<Obj>().ok();
                let current = avatar
                    .as_ref()
                    .and_then(|m| crate::any_dict::element(&node.get("_riders")).get(&m.get("id")))
                    .and_then(|v| v.try_to::<Gd<Node2D>>().ok());
                if let (Some(avatar), Some(mut rider)) = (avatar, current)
                    && own & 4096 == 0
                    && rider.is_class("GSSimHungryRiderNode")
                    && avatar.get("avatar") == rider.get("avatar")
                {
                    crate::hunger_canvas::rider::resize(
                        &mut rider,
                        (p[i + 3] * 0.55).clamp(10., 90.),
                    );
                    continue;
                }
                node.call(
                    "_on_rider_changed",
                    vslice![
                        monster,
                        Vector2::new(p[i + 1] as f32, p[i + 2] as f32),
                        p[i + 3]
                    ],
                );
            }
        }
    }
    if own & 2048 != 0 {
        node.call("_draw_beacons", vslice![canvas, view]);
    } else {
        let beacons = node.get("_beacons").to::<AnyDictionary>();
        if !beacons.is_empty() {
            let px = camera.map_or(1., |cam| 1. / cam.get_zoom().x.abs().max(0.001));
            canvas
                .bind()
                .beacons(item, view, screen, beacons, all, me, px);
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node2D,init,tool)]
pub struct GSSimHungryRenderer {
    base: Base<Node2D>,
}
#[godot_api]
impl INode2D for GSSimHungryRenderer {
    fn process(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut node = self.to_gd().upcast::<Object>();
        let mut free = self.base_mut();
        if RENDER.own(&node) & 1 != 0 {
            node.call("present_beacons", vslice![delta]);
        } else {
            beacons(&mut node, delta);
        }
        free.queue_redraw();
    }
    fn draw(&mut self) {
        let item = self.to_gd().upcast::<CanvasItem>();
        let _free = self.base_mut();
        draw(item.clone().upcast(), item);
    }
}
#[godot_api]
impl GSSimHungryRenderer {
    #[func(gd_self)]
    fn forget(this: Gd<Self>, player_id: i64) {
        let renderer = this.upcast::<Object>();
        renderer
            .get("_beacons")
            .to::<VarDictionary>()
            .remove(player_id);
        if let Some(rider) = renderer
            .get("_riders")
            .to::<VarDictionary>()
            .remove(player_id)
            .and_then(|v| v.try_to::<Gd<Node>>().ok())
            .filter(Gd::is_instance_valid)
        {
            rider.clone().queue_free();
        }
    }
    #[func(gd_self)]
    fn present_beacons(this: Gd<Self>, delta: f64) -> i64 {
        beacons(&mut this.upcast(), delta)
    }
}
#[derive(GodotClass)]
#[class(base=Node2D,init)]
pub struct GSSimHungryFalls {
    base: Base<Node2D>,
}
#[godot_api]
impl INode2D for GSSimHungryFalls {
    fn process(&mut self, delta: f64) {
        let host = self.to_gd().upcast::<Object>();
        let mut free = self.base_mut();
        let mut falls = host.get("_live").to::<AnyArray>();
        if falls.is_empty() {
            return;
        }
        if crate::hunger_fall::advance(&falls, obj(&host, "world"), delta) == 0 {
            falls.clear();
        }
        free.queue_redraw();
    }
    fn draw(&mut self) {
        let mut item = self.to_gd().upcast::<CanvasItem>();
        let _free = self.base_mut();
        let falls = item.get("_live").to::<AnyArray>();
        if !falls.is_empty() {
            crate::hunger_fall::draw(&mut item, &falls);
        }
    }
}
