//! The game template's client (gs-game-template `tpl_client.gd`, `tpl_bridge.gd`, `tpl_view.gd`): the intent and
//! the ticks of a frame, one client tick's input packet, and the drawing of the arena.
//!
//! The netcode stays gs-net's script: its clock, buffers and wire are called, once a tick or a frame, never once
//! a player. The game's own methods (`_intent`, `client_tick`, `player`, `tick`, `to_arena`, `frame_alpha`) are
//! called by name, so a script that overrides one is honoured.

use std::cell::RefCell;
use std::f32::consts::TAU;

use godot::classes::{CanvasItem, Engine, Font, Input, Node2D, ThemeDb, Time};
use godot::global::{HorizontalAlignment, Key};
use godot::prelude::*;

use crate::names::{alive, names, read, write};

names!(Keys {
    platform, steer, game, view, net, clock, link, local_id, intent, position, size, arena, coins, players, name,
    drawn_from, drawn_two_back, touching = "_touching", touch_at = "_touch_at", gestures = "_gestures",
    tick, delta, movement = "move", bridge,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The ring around your own disc.
const RING: f32 = 3.0;

/// The script's classes and statics the input packet is built from.
#[derive(Clone)]
struct Wire {
    command: Gd<Object>,
    writer: Gd<Object>,
    reader: Gd<Object>,
    input: Gd<Object>,
}

/// A player's disc position `alpha` of the way through its last tick; see `TplGame.Player.drawn_position`.
fn drawn_at(who: &Gd<Object>, keys: &Keys, alpha: f32, radius: f32) -> Vector2 {
    let position: Vector2 = read(who, &keys.position);
    let from: Vector2 = read(who, &keys.drawn_from);
    if !from.is_finite() {
        return position;
    }
    let step = position - from;
    // More than a body's width in one tick is a teleport, never motion to draw through.
    if step.length() > radius * 2.0 {
        return position;
    }
    if alpha > 1.0 {
        return position + step * (alpha - 1.0).min(1.0);
    }
    if alpha < 0.0 {
        let two_back: Vector2 = read(who, &keys.drawn_two_back);
        if !two_back.is_finite() {
            return from;
        }
        return two_back.lerp(from, (alpha + 1.0).max(0.0));
    }
    from.lerp(position, alpha)
}

/// The same on every machine because it comes from the id.
fn colour(id: i64) -> Color {
    Color::from_hsv((id as f64 * 0.618034).rem_euclid(1.0), 0.6, 0.95)
}

fn held_down(key: Key, other: Key) -> f32 {
    let input = Input::singleton();
    if input.is_physical_key_pressed(key) || input.is_physical_key_pressed(other) {
        1.0
    } else {
        0.0
    }
}

fn centred(canvas: &mut Gd<CanvasItem>, font: &Gd<Font>, at: Vector2, text: &GString, size: i32) {
    canvas
        .draw_string_ex(font, at, text)
        .alignment(HorizontalAlignment::CENTER)
        .width(120.0)
        .font_size(size)
        .done();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCoinClient {
    wire: RefCell<Option<Wire>>,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimCoinClient {
    /// Once, by the bridge: the command, writer, reader and input scripts.
    #[func]
    fn wire(&self, command: Gd<Object>, writer: Gd<Object>, reader: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimCoinClient.wire");
        *self.wire.borrow_mut() = Some(Wire {
            command,
            writer,
            reader,
            input,
        });
    }

    /// Where the player wants to go, length 0..1: the `steer` hook, keys, or a finger (or a held mouse button).
    /// Zero while the platform blocks input, before the hook.
    #[func]
    fn intent(&self, client: Gd<Object>, player_radius: f64) -> Vector2 {
        crate::calls::hit("GSSimCoinClient.intent");
        KEYS.with(|keys| {
            if let Some(mut platform) = alive::<Object>(&client, &keys.platform)
                && platform.call("is_input_blocked", &[]).booleanize()
            {
                return Vector2::ZERO;
            }
            let steer = client.get(&keys.steer).try_to::<Callable>().ok();
            if let Some(steer) = steer.filter(Callable::is_valid) {
                return steer.call(&[]).try_to().unwrap_or(Vector2::ZERO);
            }
            let pressed = Vector2::new(
                held_down(Key::D, Key::RIGHT) - held_down(Key::A, Key::LEFT),
                held_down(Key::S, Key::DOWN) - held_down(Key::W, Key::UP),
            );
            if pressed != Vector2::ZERO {
                return pressed.normalized();
            }
            if !client.get(&keys.touching).booleanize() {
                return Vector2::ZERO;
            }
            let (Some(mut game), Some(mut view)) = (
                alive::<Object>(&client, &keys.game),
                alive::<Object>(&client, &keys.view),
            ) else {
                return Vector2::ZERO;
            };
            let local = client.get(&keys.local_id);
            let Ok(me) = game.call("player", &[local]).try_to::<Gd<Object>>() else {
                return Vector2::ZERO;
            };
            let touch = client.get(&keys.touch_at);
            let target: Vector2 = view
                .call("to_arena", &[touch])
                .try_to()
                .unwrap_or(Vector2::ZERO);
            // Read again: `to_arena` ran script.
            let toward = target - read::<Vector2>(&me, &keys.position);
            if toward.length() > player_radius as f32 * 0.5 {
                toward.normalized()
            } else {
                Vector2::ZERO
            }
        })
    }

    /// One physics frame: offline the game's tick, connected as many client ticks as the clock says.
    #[func]
    fn client_physics(&self, mut client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimCoinClient.client_physics");
        KEYS.with(|keys| {
            let intent = client.call("_intent", &[]);
            let local = client.get(&keys.local_id);
            let Some(net) = alive::<Object>(&client, &keys.net) else {
                let Some(mut game) = alive::<Object>(&client, &keys.game) else {
                    return;
                };
                if let Ok(mut me) = game.call("player", &[local]).try_to::<Gd<Object>>() {
                    me.set(&keys.intent, &intent);
                }
                game.call("tick", &[delta.to_variant()]);
                return;
            };
            let Some(mut clock) = alive::<Object>(&net, &keys.clock) else {
                return;
            };
            // The clock decides how many ticks this frame is worth and which tick an input is for, a little
            // ahead of the server; earlier passes count back from `input_tick`.
            let ticks: i64 = clock
                .call("advance", &[delta.to_variant()])
                .try_to()
                .unwrap_or(0);
            let local_id: i64 = local.try_to().unwrap_or(0);
            for pass in 0..ticks {
                if !clock.call("is_synced", &[]).booleanize() || local_id == 0 {
                    continue;
                }
                let latest: i64 = clock.call("input_tick", &[]).try_to().unwrap_or(0);
                if let Some(mut bridge) = alive::<Object>(&client, &keys.bridge) {
                    bridge.call(
                        "client_tick",
                        &[(latest - (ticks - 1 - pass)).to_variant(), intent.clone()],
                    );
                }
            }
        });
    }

    /// One client tick: send the intent with the copies before it, then predict with exactly what the server
    /// will read.
    #[func]
    fn client_tick(&self, bridge: Gd<Object>, tick: i64, movement: Vector2, input_copies: i64) {
        crate::calls::hit("GSSimCoinClient.client_tick");
        let Some(mut wire) = self.wire.borrow().clone() else {
            return;
        };
        KEYS.with(|keys| {
            let (Some(mut net), Some(mut game)) = (
                alive::<Object>(&bridge, &keys.net),
                alive::<Object>(&bridge, &keys.game),
            ) else {
                return;
            };
            let Some(mut clock) = alive::<Object>(&net, &keys.clock) else {
                return;
            };
            let (Ok(mut command), Ok(mut bytes), Ok(mut sent)) = (
                wire.command.call("new", &[]).try_to::<Gd<Object>>(),
                wire.writer.call("new", &[]).try_to::<Gd<Object>>(),
                wire.command.call("new", &[]).try_to::<Gd<Object>>(),
            ) else {
                return;
            };
            write(&mut command, &keys.tick, tick);
            command.set(&keys.delta, &clock.call("tick_duration", &[]));
            write(&mut command, &keys.movement, movement);

            // Decoded again before it is kept or predicted with: the server simulates the quantised value.
            // Not sanitised, because it is resent as a copy and must encode back to the same bits.
            command.call("write", &[bytes.to_variant()]);
            let encoded = bytes.call("to_bytes", &[]);
            let Ok(reader) = wire.reader.call("new", &[encoded]).try_to::<Gd<Object>>() else {
                return;
            };
            sent.call("read", &[reader.to_variant()]);
            let Ok(mut history) = net.call("local_inputs", &[]).try_to::<Gd<Object>>() else {
                return;
            };
            history.call("push", &[sent.to_variant()]);

            // `recent` returns a fresh typed array: this one goes last whatever the history did with it.
            let mut copies = history.call(
                "recent",
                &[(input_copies - 1).to_variant(), (tick - 1).to_variant()],
            );
            copies.call("append", &[sent.to_variant()]);
            let Ok(mut batch) = wire.writer.call("new", &[]).try_to::<Gd<Object>>() else {
                return;
            };
            wire.input
                .call("write_batch", &[batch.to_variant(), copies]);
            let mut payload: PackedByteArray =
                net.call("encode_ack", &[]).try_to().unwrap_or_default();
            let body: PackedByteArray = batch.call("to_bytes", &[]).try_to().unwrap_or_default();
            payload.extend_array(&body);
            if let Some(mut link) = alive::<Object>(&bridge, &keys.link) {
                link.call("send_input", &[payload.to_variant()]);
            }
            let local = bridge.get(&keys.local_id);
            if let Ok(mut me) = game.call("player", &[local]).try_to::<Gd<Object>>() {
                me.set(&keys.intent, &sent.get(&keys.movement));
            }
            net.call("client_tick", &[tick.to_variant()]);
        });
    }

    /// Where to draw `who`, `alpha` of the way through its last tick.
    #[func]
    fn drawn_position(&self, who: Gd<Object>, alpha: f64, player_radius: f64) -> Vector2 {
        crate::calls::hit("GSSimCoinClient.drawn_position");
        KEYS.with(|keys| drawn_at(&who, keys, alpha as f32, player_radius as f32))
    }

    /// The player's colour.
    #[func]
    fn colour_of(&self, id: i64) -> Color {
        crate::calls::hit("GSSimCoinClient.colour_of");
        colour(id)
    }

    /// How far through its tick a frame drawn now is: the clock's `render_alpha`, else the engine's fraction.
    #[func]
    fn frame_alpha(&self, render_clock: Variant) -> f64 {
        crate::calls::hit("GSSimCoinClient.frame_alpha");
        if let Ok(mut clock) = render_clock.try_to::<Gd<Object>>()
            && clock.is_instance_valid()
            && clock.has_method("render_alpha")
        {
            return clock.call("render_alpha", &[]).try_to().unwrap_or(0.0);
        }
        Engine::singleton()
            .get_physics_interpolation_fraction()
            .clamp(0.0, 1.0)
    }

    /// Once a frame: scales the largest arena to the window, letterboxed, centres the one being played in it,
    /// and asks for a redraw.
    #[func]
    fn frame_view(&self, mut view: Gd<Node2D>, largest: Vector2) {
        crate::calls::hit("GSSimCoinClient.frame_view");
        KEYS.with(|keys| {
            let window = view.get_viewport_rect().size;
            let fit = (window.x / largest.x).min(window.y / largest.y);
            let walls =
                alive::<Object>(&view, &keys.game).map_or(largest, |game| read(&game, &keys.size));
            view.set_scale(Vector2::new(fit, fit));
            view.set_position((window - walls * fit) * 0.5);
            view.queue_redraw();
        });
    }

    /// The view's `_draw`: the arena, the coins, the players.
    #[func]
    fn draw_view(&self, view: Gd<Node2D>, player_radius: f64, coin_radius: f64) {
        crate::calls::hit("GSSimCoinClient.draw_view");
        KEYS.with(|keys| {
            let mut canvas = view.clone().upcast::<CanvasItem>();
            let zoom = view.get_scale().x;
            let outside = Rect2::new(
                -view.get_position() / zoom,
                view.get_viewport_rect().size / zoom,
            );
            // Everything outside the walls, so a small arena sits in the dark rather than in grey.
            canvas.draw_rect(outside, Color::from_rgb(0.05, 0.06, 0.08));
            let Some(game) = alive::<Object>(&view, &keys.game) else {
                return;
            };
            let walls = Rect2::new(Vector2::ZERO, read(&game, &keys.size));
            let arena: VarDictionary = read(&game, &keys.arena);
            let floor: Color = arena
                .get("floor")
                .and_then(|value| value.try_to().ok())
                .unwrap_or(Color::BLACK);
            canvas.draw_rect(walls, floor);
            canvas
                .draw_rect_ex(walls, Color::from_rgb(0.35, 0.4, 0.5))
                .filled(false)
                .width(4.0)
                .done();
            let coins: Array<Vector2> = read(&game, &keys.coins);
            for spot in coins.iter_shared() {
                canvas.draw_circle(spot, coin_radius as f32, Color::from_rgb(0.96, 0.77, 0.26));
            }

            let Some(font) = ThemeDb::singleton().get_fallback_font() else {
                return;
            };
            let alpha: f64 = view
                .clone()
                .upcast::<Object>()
                .call("frame_alpha", &[])
                .try_to()
                .unwrap_or(0.0);
            let players: VarDictionary = read(&game, &keys.players);
            let gestures: VarDictionary = read(&view, &keys.gestures);
            let local: i64 = read(&view, &keys.local_id);
            let now = Time::singleton().get_ticks_msec() as i64;
            let radius = player_radius as f32;
            for (id, who) in players.iter_shared() {
                let (Ok(number), Ok(who)) = (id.try_to::<i64>(), who.try_to::<Gd<Object>>()) else {
                    continue;
                };
                // Between this player's last two ticks, when they are simulated here.
                let at = drawn_at(&who, keys, alpha as f32, radius);
                canvas.draw_circle(at, radius, colour(number));
                if number == local {
                    canvas
                        .draw_arc_ex(at, radius + RING, 0.0, TAU, 32, Color::WHITE)
                        .width(RING)
                        .done();
                }
                let name: GString = read(&who, &keys.name);
                centred(
                    &mut canvas,
                    &font,
                    at + Vector2::new(-60.0, -radius - 8.0),
                    &name,
                    16,
                );
                let Some(shown) = gestures
                    .get(&id)
                    .and_then(|value| value.try_to::<VarArray>().ok())
                else {
                    continue;
                };
                if shown.len() > 1 && now < shown.at(1).try_to::<i64>().unwrap_or(0) {
                    let text: GString = shown.at(0).try_to().unwrap_or_default();
                    centred(
                        &mut canvas,
                        &font,
                        at + Vector2::new(-60.0, radius + 18.0),
                        &text,
                        14,
                    );
                }
            }
        });
    }
}
