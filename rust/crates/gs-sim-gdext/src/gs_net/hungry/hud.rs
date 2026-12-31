//! Hungario's HUD reads the local monster and the same arena as the renderer.
use super::{Obj, flag, monster, monsters, num, obj, whole};
use crate::game_hud::{blind, label};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Control, Engine, IControl, Time};
use godot::prelude::*;
use std::f32::consts::TAU;

static HUD: Stock = Stock::new(
    "hungry_hud.gd",
    &[
        "present_blind",
        "make_room",
        "_refresh_clock",
        "_refresh_vote",
        "_refresh_carry",
        "_refresh_mass",
        "_refresh_status",
        "_me",
        "_watched",
        "covered_rect",
        "_board_row_height",
        "refresh_leaderboard",
    ],
);
static STRIP: Stock = Stock::new("gs_score_strip.gd", &["show_clock"]);
static MATCH: Stock = Stock::new("gs_match.gd", &["seconds_remaining"]);
static NET: Stock = Stock::new("hungry_match_net.gd", &["seconds_remaining", "state_name"]);
static MONSTER: Stock = Stock::new(
    "hungry_monster.gd",
    &["carried_names", "mass", "piece_count"],
);
fn me(hud: &Obj) -> Option<Obj> {
    if HUD.own(hud) & 128 != 0 {
        return hud.clone().call("_me", &[]).try_to().ok();
    }
    monster(&obj(hud, "world")?, whole(hud, "player_id"))
}
fn watched(hud: &Obj) -> Option<Obj> {
    if HUD.own(hud) & 256 != 0 {
        return hud.clone().call("_watched", &[]).try_to().ok();
    }
    let source = hud.get("watching_source").try_to::<Callable>().ok()?;
    if let Some(host) = source.object().filter(|host| {
        host.is_class("GSSimHungryClientNode")
            && source.method_name().is_some_and(|name| name == "_watched")
    }) {
        return super::client::watched(&host);
    }
    if source.is_valid() {
        source.call(&[]).try_to().ok()
    } else {
        None
    }
}
pub(crate) fn mass_value(hud: &Obj) -> f64 {
    let Some(monster) = me(hud) else { return 0. };
    if MONSTER.own(&monster) & 2 != 0 {
        return monster.clone().call("mass", &[]).to();
    }
    super::mass(&monster)
}
fn state_label(state: i64) -> GString {
    GString::from(match state {
        0 => "Idle",
        1 => "Warmup",
        2 => "Countdown",
        3 => "Live",
        4 => "Intermission",
        5 => "Match End",
        _ => "?",
    })
}
fn remaining(world: &Obj, bridge: Option<Obj>) -> Option<(f64, GString)> {
    if let Some(mut net) = bridge.and_then(|b| obj(&b, "_match_behaviour")) {
        let tick = whole(world, "_tick");
        let rate = whole(world, "tick_rate").max(1);
        if !NET.extends(&net) || NET.own(&net) != 0 {
            return Some((
                net.call("seconds_remaining", vslice![tick, rate]).to(),
                net.call("state_name", &[]).call("capitalize", &[]).to(),
            ));
        }
        let end = whole(&net, "net_ends_at");
        let seconds = if end <= 0 {
            -1.
        } else {
            (end - tick).max(0) as f64 / rate as f64
        };
        return Some((seconds, state_label(whole(&net, "net_state"))));
    }
    let mut game = obj(world, "match_node")?;
    let state = whole(&game, "state");
    if !MATCH.extends(&game) || MATCH.own(&game) != 0 {
        return Some((game.call("seconds_remaining", &[]).to(), state_label(state)));
    }
    let rules = obj(&game, "rules")?;
    let config = obj(&game, "config")?;
    let elapsed = (whole(&game, "_current_tick") - whole(&game, "state_since_tick")) as f64
        / num(&config, "tick_rate").max(1.);
    let limit = match state {
        1 => num(&rules, "warmup_sec"),
        2 => num(&rules, "countdown_sec"),
        3 => num(&rules, "time_limit_sec"),
        4 => num(&rules, "intermission_sec"),
        _ => return Some((-1., state_label(state))),
    };
    let seconds = if (state == 1 || state == 3) && limit <= 0. {
        -1.
    } else {
        (limit - elapsed).max(0.)
    };
    Some((seconds, state_label(state)))
}
fn clock(hud: &Obj, world: &Obj) {
    let Some(mut strip) = obj(hud, "strip") else {
        return;
    };
    let (seconds, state) = remaining(world, obj(hud, "bridge")).unwrap_or((-1., GString::new()));
    let time = seconds.ceil() as i64;
    let text = if seconds < 0. {
        String::new()
    } else if time >= 3600 {
        format!("{}:{:02}:{:02}", time / 3600, time / 60 % 60, time % 60)
    } else {
        format!("{}:{:02}", time / 60, time % 60)
    };
    let low = seconds >= 0. && seconds <= 10.;
    let target = if seconds < 0. { state } else { GString::new() };
    if !STRIP.extends(&strip) || STRIP.own(&strip) != 0 {
        strip.call("show_clock", vslice![text, low, target]);
        return;
    }
    if strip.get("clock").stringify() == text.as_str()
        && flag(&strip, "clock_low") == low
        && strip.get("target").stringify() == target
        && strip.get("mode_name").stringify().is_empty()
    {
        return;
    }
    strip.set("clock", &text.to_variant());
    strip.set("clock_low", &low.to_variant());
    strip.set("target", &target.to_variant());
    strip.set("mode_name", &GString::new().to_variant());
    if let Ok(mut control) = strip.try_cast::<Control>() {
        control.queue_redraw();
    }
}
fn covered(hud: &Gd<Control>) -> Rect2 {
    if HUD.own(hud) & 512 != 0 {
        return hud.clone().call("covered_rect", &[]).to();
    }
    let Some(tree) = hud.get_tree() else {
        return Rect2::default();
    };
    if !tree.has_group("gs_hud_cover") {
        return Rect2::default();
    }
    let inverse = hud.get_global_transform_with_canvas().affine_inverse();
    let mut cover = Rect2::default();
    for item in tree.get_nodes_in_group("gs_hud_cover").iter_shared() {
        let Ok(other) = item.try_cast::<Control>() else {
            continue;
        };
        if &other == hud || !other.is_visible_in_tree() || hud.is_ancestor_of(&other) {
            continue;
        }
        let rect = inverse
            * (other.get_global_transform_with_canvas()
                * Rect2::new(Vector2::ZERO, other.get_size()));
        if rect.has_area() {
            cover = if cover.has_area() {
                cover.merge(rect)
            } else {
                rect
            };
        }
    }
    cover
}
fn row_height(hud: &Gd<Control>, board: &Gd<Control>) -> Vector2 {
    if HUD.own(hud) & 1024 != 0 {
        return hud.clone().call("_board_row_height", &[]).to();
    }
    if let Some(grid) = board
        .get_node_or_null("Grid")
        .and_then(|node| node.try_cast::<Control>().ok())
        && let Some(first) = grid
            .get_child(0)
            .and_then(|node| node.try_cast::<Control>().ok())
    {
        let height = first.get_combined_minimum_size().y;
        if height > 0. {
            return Vector2::new(height, grid.get_theme_constant("separation") as f32);
        }
    }
    Vector2::new(26., 4.)
}
fn room(hud: &mut Gd<Control>) {
    let Ok(mut board) = hud.get("leaderboard").try_to::<Gd<Control>>() else {
        return;
    };
    let home = Rect2::new(
        Vector2::new(hud.get_size().x - 280., 16.),
        Vector2::new(264., 264.),
    );
    let cover = covered(hud);
    let rows = if cover.has_area() && cover.intersects(home) {
        let row = row_height(hud, &board);
        ((cover.position.y - 24. + row.y) / (row.x + row.y))
            .floor()
            .clamp(0., 10.) as i64
    } else {
        -1
    };
    if whole(hud.upcast_ref(), "_board_room") == rows {
        return;
    }
    hud.set("_board_room", &rows.to_variant());
    board.set("show_header", &(rows < 0).to_variant());
    board.set("max_rows", &(if rows < 0 { 10 } else { rows }).to_variant());
    board.set_visible(rows != 0);
    let bottom = if rows < 0 {
        280.
    } else {
        (cover.position.y - 8.).max(16.)
    };
    board.set("offset_bottom", &bottom.to_variant());
    hud.call("refresh_leaderboard", &[]);
}
fn carry(hud: &Obj, monster: Option<&Obj>) {
    if obj(hud, "carry_label").is_none() {
        return;
    }
    let mut items = PackedStringArray::new();
    if let Some(monster) = monster {
        if MONSTER.own(monster) & 1 != 0 {
            items = monster.clone().call("carried_names", &[]).to();
        } else {
            for value in monster.get("carried").to::<AnyArray>().iter_shared() {
                items.push(&value.stringify());
            }
        }
    }
    let text = if items.is_empty() {
        "carrying nothing".to_string()
    } else {
        format!(
            "carrying  {}",
            items
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("  ")
        )
    };
    label(hud, "carry_label", &text);
    if let Some(mut touch) = obj(hud, "touch") {
        let next = items
            .get(0)
            .map_or_else(StringName::default, |item| StringName::from(&item));
        if touch.get("_carried").to::<StringName>() != next {
            touch.call("show_carried", vslice![items]);
        }
    }
}
fn status(hud: &Obj, monster: Option<&Obj>) {
    let text = match monster {
        None => "joining…".to_string(),
        Some(monster) if !flag(monster, "alive") => {
            watched(hud).filter(|watch| watch != monster).map_or_else(
                || "eaten — respawning".to_string(),
                |watch| format!("eaten — watching {}", watch.get("display_name").stringify()),
            )
        }
        Some(monster) => {
            let count = if MONSTER.own(monster) & 4 != 0 {
                monster.clone().call("piece_count", &[]).to()
            } else {
                crate::net_glue::len(&monster.get("pieces"))
            };
            if count > 1 {
                format!("{count} pieces — let go of the mouse to gather")
            } else {
                String::new()
            }
        }
    };
    label(hud, "status_label", &text);
}
pub(crate) fn frame(mut hud: Gd<Control>, delta: f64) {
    let mut node = hud.clone().upcast::<Object>();
    let Some(world) = obj(&node, "world") else {
        return;
    };
    let own = HUD.own(&node);
    let mine = me(&node);
    if own & 1 != 0 {
        node.call("present_blind", vslice![delta]);
    } else {
        blind(&hud, mine.as_ref(), delta);
    }
    if own & 2 != 0 {
        node.call("make_room", &[]);
    } else {
        room(&mut hud);
    }
    if own & 4 != 0 {
        node.call("_refresh_clock", &[]);
    } else {
        clock(&node, &world);
    }
    if own & 8 != 0 {
        node.call("_refresh_vote", &[]);
    } else if Time::singleton().get_ticks_msec() as i64 > whole(&node, "_vote_until_msec") {
        label(&node, "vote_label", "");
    }
    if own & 16 != 0 {
        node.call("_refresh_carry", &[]);
    } else {
        carry(&node, mine.as_ref());
    }
    if own & 32 != 0 {
        node.call("_refresh_mass", &[]);
    } else {
        label(
            &node,
            "mass_label",
            &format!("{} mass", mass_value(&node) as i64),
        );
    }
    if own & 64 != 0 {
        node.call("_refresh_status", &[]);
    } else {
        status(&node, mine.as_ref());
    }
}

#[derive(GodotClass)]
#[class(base=Control,init,tool)]
pub struct GSSimHungryMinimap {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHungryMinimap {
    fn process(&mut self, _delta: f64) {
        if !Engine::singleton().is_editor_hint() {
            self.base_mut().queue_redraw();
        }
    }
    fn draw(&mut self) {
        let mut map = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let size = map.get_size();
        let box_rect = Rect2::new(Vector2::ZERO, size);
        let background = map.get("background").to::<Color>();
        let border = map.get("border").to::<Color>();
        map.draw_rect(box_rect, background);
        map.draw_rect_ex(box_rect, border)
            .filled(false)
            .width(1.)
            .done();
        let Some(world) = obj(map.upcast_ref(), "world") else {
            return;
        };
        let Some(arena) = obj(&world, "arena") else {
            return;
        };
        let bounds = arena.get("bounds").to::<Rect2>();
        let local = |point: Vector2| (point - bounds.position) / bounds.size * size;
        if let Some(field) = obj(&world, "field")
            && let Some(fruit) = obj(&field, "fruit")
        {
            let colours = [
                Color::from_rgb(1., 0.72, 0.20),
                Color::from_rgb(0.85, 0.25, 0.55),
                Color::from_rgb(0.35, 0.85, 0.60),
            ];
            for index in fruit
                .get("_alive")
                .to::<AnyDictionary>()
                .keys_array()
                .iter_shared()
            {
                let id = 2_000_000 + index.to::<i64>();
                let at = super::field::position(&field, id);
                let kind = (super::field::variety(&field, id) * 3.) as usize % 3;
                map.draw_circle(local(at), 2., colours[kind]);
            }
        }
        let me = whole(map.upcast_ref(), "player_id");
        let t = (Time::singleton().get_ticks_msec() % 1000) as f32 / 1000.;
        let measure = crate::hunger::body::GSSimHungerBody::new_gd();
        for value in monsters(&world).iter_shared() {
            let Ok(monster) = value.try_to::<Obj>() else {
                continue;
            };
            if !flag(&monster, "alive") {
                continue;
            }
            let centre = local(super::client::centre(&monster));
            let mine = whole(&monster, "id") == me;
            let dot = (super::mass(&monster).sqrt() as f32 * 0.11).max(if mine { 3.5 } else { 2. });
            let mut colour = if mine {
                Color::WHITE
            } else {
                monster.get("colour").to()
            };
            map.draw_circle(centre, dot, colour);
            if flag(&monster, "beacon") {
                let beacon = Color::from_rgba(1., 0.28, 0.18, 1. - 0.7 * t);
                map.draw_arc_ex(centre, dot + 3. + 6. * t, 0., TAU, 20, beacon)
                    .width(2.)
                    .done();
            }
            let pieces = monster.get("pieces").to::<AnyArray>();
            if pieces.len() > 1 {
                let radius =
                    (measure.bind().spread(pieces) as f32 / bounds.size.x * size.x).clamp(3., 40.);
                colour.a = 0.5;
                map.draw_arc_ex(centre, radius, 0., TAU, 20, colour)
                    .width(1.)
                    .done();
            }
        }
    }
}
