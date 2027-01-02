//! The runner's HUD keeps the local inventory and blind overlay even when the timer,
//! splits, keys and movement status belong to a spectator's target.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::game_hud::{blind, clock, draw_timer, label};
use crate::net_glue::{flag, whole};
use godot::builtin::AnyDictionary;
use godot::classes::{Control, IControl, Time};
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimAirdriftHudNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimAirdriftHudNode {
    fn process(&mut self, delta: f64) {
        let hud = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        frame(hud, delta);
    }
}

#[godot_api]
impl GSSimAirdriftHudNode {
    #[func(gd_self)]
    fn place(this: Gd<Self>) {
        layout(&this.upcast());
    }
    #[func(gd_self)]
    fn present_blind(this: Gd<Self>, delta: f64) {
        let hud = this.upcast::<Control>();
        let player = local(&hud.clone().upcast());
        blind(&hud, player.as_ref(), delta);
    }
    #[func(gd_self)]
    fn timer_rect(this: Gd<Self>) -> Rect2 {
        timer_rect(&this.upcast())
    }
    /// The crosshair's `alive_source`, asked every frame: whether the local player lives. A client with no combat layer
    /// cannot tell, so it is drawn.
    #[func(gd_self)]
    fn viewer_alive(this: Gd<Self>) -> bool {
        let hud = this.upcast::<Object>();
        let combat = obj(&hud, "game").and_then(|game| obj(&game, "combat"));
        combat
            .and_then(|combat| super::kits::Kits::of(combat).health(&hud.get("player_id")))
            .is_none_or(|health| flag(&health, "alive"))
    }
    #[func(gd_self)]
    fn show_weapon(this: Gd<Self>, player: Option<Obj>) {
        weapon(&this.upcast(), player.as_ref());
    }
}

/// Where the timer's plate is drawn on the screen, empty while nothing is: `GSTimerHud`'s own corner rule.
pub(super) fn timer_rect(hud: &Obj) -> Rect2 {
    let Some(mut timer) = hud
        .get("timer_hud")
        .try_to::<Gd<Control>>()
        .ok()
        .filter(|timer| timer.is_visible_in_tree())
    else {
        return Rect2::default();
    };
    let plate: Vector2 = timer
        .call("block_size", &[])
        .try_to()
        .unwrap_or(Vector2::ZERO);
    if plate == Vector2::ZERO {
        return Rect2::default();
    }
    let as_object = timer.clone().upcast::<Object>();
    let corner = whole(&as_object, "corner");
    let margin: Vector2 = timer.get("margin").to();
    let space = timer.get_size() - plate;
    let origin = Vector2::new(
        match corner % 3 {
            1 => space.x * 0.5,
            2 => space.x - margin.x,
            _ => margin.x,
        },
        if corner >= 3 {
            space.y - margin.y
        } else {
            margin.y
        },
    );
    let on_screen = timer.get_global_transform_with_canvas();
    Rect2::new(on_screen * origin, on_screen.basis_xform(plate))
}

fn local(hud: &Obj) -> Option<Obj> {
    let game = obj(hud, "game")?;
    game.get("players")
        .to::<AnyDictionary>()
        .get(&hud.get("player_id"))?
        .try_to()
        .ok()
}

fn frame(control: Gd<Control>, delta: f64) {
    let hud = control.clone().upcast::<Object>();
    let own = local(&hud);
    blind(&control, own.as_ref(), delta);
    let Some(game) = obj(&hud, "game") else {
        return;
    };
    let now = Time::singleton().get_ticks_msec() as f64 / 1000.0;
    if now > num(&hud, "_notice_until") {
        label(&hud, "_notice", "");
    }
    layout(&control);
    let shown = hud.get("followed_id").to::<StringName>();
    let mine = shown.is_empty() || shown == hud.get("player_id").to::<StringName>();
    let player = if mine {
        own.clone()
    } else {
        game.get("players")
            .to::<AnyDictionary>()
            .get(&shown)
            .and_then(|v| v.try_to::<Obj>().ok())
            .or(own.clone())
    };
    let Some(player) = player else {
        return;
    };
    weapon(&hud, if mine { own.as_ref() } else { None });
    if let Ok(block) = hud.get("timer_hud").try_to::<Gd<Control>>() {
        draw_timer(block, &player);
    }
    let run = obj(&player, "timer").and_then(|timer| obj(&timer, "run"));
    if let Some(mut splits) = obj(&hud, "splits_panel").filter(|panel| flag(panel, "visible")) {
        splits.call("show_run", &[run.to_variant()]);
    }
    let controller = obj(&player, "controller");
    let cmd = controller
        .as_ref()
        .and_then(|controller| obj(controller, "current_command"));
    if let Ok(mut keys) = hud.get("_keys").try_to::<Gd<Control>>() {
        let movement = cmd
            .as_ref()
            .map_or(Vector2::ZERO, |cmd| cmd.get("move").to());
        let buttons = cmd.as_ref().map_or(0, |cmd| whole(cmd, "buttons"));
        let pressed = i64::from(movement.y > 0.1)
            | i64::from(movement.x < -0.1) << 1
            | i64::from(movement.y < -0.1) << 2
            | i64::from(movement.x > 0.1) << 3
            | (buttons & 3) << 4;
        if whole(&keys.clone().upcast(), "pressed") != pressed {
            keys.set("pressed", &pressed.to_variant());
            keys.queue_redraw();
        }
    }
    let maps = obj(&game, "maps");
    let mut parts = vec![
        maps.as_ref()
            .and_then(|maps| obj(maps, "current"))
            .map_or_else(
                || "-".to_owned(),
                |map| {
                    let display = map.get("display_name").to::<GString>();
                    let name = if display.is_empty() {
                        map.get("id").stringify().to_string()
                    } else {
                        display.to_string()
                    };
                    let pack = map.get("pack_title").to::<GString>();
                    if pack.is_empty() {
                        name
                    } else {
                        format!("{name} [{pack}]")
                    }
                },
            ),
    ];
    let local = maps
        .as_ref()
        .filter(|maps| obj(maps, "time_limit").is_some_and(|time| num(&time, "duration") > 0.0));
    if let Some(time) = clock(&hud, local, now) {
        parts.push(time);
    }
    let bhop = obj(&game, "config").is_some_and(|config| flag(&config, "auto_bhop"));
    parts.push(if bhop { "autobhop on" } else { "autobhop off" }.to_owned());
    if let Some(camera) = obj(&player, "camera") {
        parts.push(
            if whole(&camera, "mode") == 1 {
                "third person"
            } else {
                "first person"
            }
            .to_owned(),
        );
    }
    if run.is_some_and(|run| flag(&run, "used_checkpoints")) {
        parts.push("PRACTICE".to_owned());
    }
    if controller
        .and_then(|c| obj(&c, "state"))
        .is_some_and(|state| crate::script_answers::stance(&state).grounded)
    {
        parts.push("ground".to_owned());
    }
    label(&hud, "_status", &parts.join("   ·   "));
}

fn weapon(hud: &Obj, player: Option<&Obj>) {
    let (Ok(mut ammo), Ok(mut icon)) = (
        hud.get("ammo").try_to::<Gd<Control>>(),
        hud.get("weapon_icon").try_to::<Gd<Control>>(),
    ) else {
        return;
    };
    let id = player
        .map(|p| p.get("held_weapon").to::<StringName>())
        .unwrap_or_default();
    if hud.get("_weapon_shown") == id.to_variant() {
        return;
    }
    hud.clone().set("_weapon_shown", &id.to_variant());
    if id.is_empty() {
        ammo.call("clear", &[]);
        icon.set_visible(false);
        return;
    }
    let Some(mut icons) = obj(hud, "_icons") else {
        return;
    };
    let sprite = icons.call("texture", &[id.to_variant()]);
    icon.set("texture", &sprite);
    icon.set_visible(!sprite.is_nil());
    icons.call("filter", vslice![icon, true]);
    let defs = hud.get("_weapon_table").to::<AnyDictionary>();
    let title = defs
        .get(&id)
        .and_then(|row| row.try_to::<Obj>().ok())
        .map(|def| def.get("display_name"))
        .unwrap_or_else(|| id.to_variant().stringify().to_variant());
    ammo.call("show_ammo", vslice![title, -1_i64, -1_i64, false, true]);
}

fn place(mut piece: Gd<Control>, at: Vector2, size: Vector2) {
    if piece.get_position() != at {
        piece.set_position(at);
    }
    if piece.get_size() != size {
        piece.set("size", &size.to_variant());
    }
}

fn layout(hud: &Gd<Control>) {
    if !hud.is_inside_tree() {
        return;
    }
    let Ok(mut timer) = hud.get("timer_hud").try_to::<Gd<Control>>() else {
        return;
    };
    let area = hud.get_size();
    let positions = hud.get("positions").to::<AnyDictionary>();
    let clamp = |at: Vector2, size: Vector2| {
        Vector2::new(
            at.x.clamp(0.0, (area.x - size.x).max(0.0)),
            at.y.clamp(0.0, (area.y - size.y).max(0.0)),
        )
    };
    let dragged = |id: &str, size: Vector2| {
        positions
            .get(&StringName::from(id))
            .map(|centre| clamp(centre.to::<Vector2>() * area - size * 0.5, size))
    };
    let mut block = timer.call("block_size", &[]).to::<Vector2>();
    if block == Vector2::ZERO {
        block = Vector2::new(220.0, 64.0);
    }
    let placement = hud.get("_timer_placement").stringify().to_string();
    let (corner, margin) = if let Some(at) = dragged("timer", block) {
        (0_i64, at)
    } else {
        let corner = match placement.as_str() {
            "top_left" => 0,
            "top_centre" => 1,
            "top_right" => 2,
            "bottom_left" => 3,
            "bottom_right" => 5,
            _ => 4,
        };
        (
            corner,
            Vector2::new(
                24.0,
                if placement.starts_with("top") {
                    56.0
                } else {
                    92.0
                },
            ),
        )
    };
    if timer.get("corner").to::<i64>() != corner {
        timer.set("corner", &corner.to_variant());
    }
    if timer.get("margin").to::<Vector2>() != margin {
        timer.set("margin", &margin.to_variant());
    }
    let x = match corner % 3 {
        1 => (area.x - block.x) * 0.5,
        2 => area.x - block.x - margin.x,
        _ => margin.x,
    };
    let y = if corner >= 3 {
        area.y - block.y - margin.y
    } else {
        margin.y
    };
    let clock = Rect2::new(Vector2::new(x, y), block);
    if let Ok(mut keys) = hud.get("_keys").try_to::<Gd<Control>>() {
        let mut size = keys.get_combined_minimum_size();
        size.x = size.x.max(260.0);
        let below = y + block.y + 12.0;
        let top = if below + size.y <= area.y - 8.0 {
            below
        } else {
            y - size.y - 12.0
        };
        let at = dragged("keys", size)
            .unwrap_or_else(|| clamp(Vector2::new(x + (block.x - size.x) * 0.5, top), size));
        keys.set_visible(hud.get("_show_keys").booleanize());
        place(keys, at, size);
    }
    if let Ok(mut status) = hud.get("_status").try_to::<Gd<Control>>() {
        status.set_visible(hud.get("_show_status").booleanize());
        let mut size = status.get_combined_minimum_size();
        size.x = size.x.max(200.0);
        let (at, size) = dragged("status", size).map_or(
            (Vector2::new(0.0, 14.0), Vector2::new(area.x, 26.0)),
            |at| (at, size),
        );
        place(status, at, size);
    }
    let size = Vector2::new(290.0, 70.0);
    let mut at = area - size - Vector2::new(24.0, 14.0);
    if clock.intersects(Rect2::new(at, size)) {
        at.y = y - size.y - 8.0;
    }
    let at = clamp(at, size);
    if let Ok(ammo) = hud.get("ammo").try_to::<Gd<Control>>() {
        place(ammo, at, size);
    }
    if let Ok(icon) = hud.get("weapon_icon").try_to::<Gd<Control>>() {
        let size = Vector2::new(290.0, 56.0);
        place(icon, clamp(at - Vector2::new(0.0, 58.0), size), size);
    }
    if let Ok(list) = hud.get("_spectators").try_to::<Gd<Control>>() {
        let size = if hud
            .get("_spectator_names")
            .to::<PackedStringArray>()
            .is_empty()
        {
            Vector2::new(150.0, 60.0)
        } else {
            list.get_combined_minimum_size()
        };
        let at = dragged("spectators", size).unwrap_or(Vector2::new(
            area.x - size.x - 18.0,
            (area.y - size.y) * 0.42,
        ));
        place(list, at, size);
    }
}
