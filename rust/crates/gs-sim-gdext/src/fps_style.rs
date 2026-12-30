//! `GSSimFpsStyle`: what a movement style forbids, taken out of a player's command: `GSFpsStyle.filter_command` in one call.
//! It runs on both ends and for every player's tick, replays included.

use godot::prelude::*;

use crate::names::{names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

static STYLE: Stock = Stock::new("gs_fps_style.gd", &["filter_command", "apply_key_preset"]);
const FILTER: u32 = 1;
const PRESET: u32 = 1 << 1;

/// `GSFpsCommand.BUTTON_CROUCH`.
const CROUCH: i64 = 1 << 1;

names!(Keys {
    back = "block_back",
    buttons,
    crouch = "block_crouch",
    forward = "block_forward",
    left = "block_left",
    one_strafe = "one_strafe_key_only",
    preset = "key_preset",
    right = "block_right",
    wish = "move",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimFpsStyle {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFpsStyle {
    /// Clears the keys [param style] blocks from [param command], in place. Doing it twice changes nothing more.
    #[func(gd_self)]
    fn filter(_this: Gd<Self>, mut style: Obj, mut command: Obj) {
        crate::calls::hit("GSSimFpsStyle.filter");
        clear(&mut style, &mut command);
    }

    /// Writes the key blocks [param style]'s preset implies into its four flags; a custom one keeps them.
    #[func(gd_self)]
    fn preset(_this: Gd<Self>, mut style: Obj) {
        crate::calls::hit("GSSimFpsStyle.preset");
        KEYS.with(|k| set_blocks(k, &mut style));
    }
}

/// [param style]'s own `filter_command` when its class has one, else the stock rules without a script call.
#[cfg_attr(not(all(feature = "motor", feature = "volumes")), expect(dead_code))]
pub(crate) fn apply(style: &mut Obj, command: &mut Obj) {
    if STYLE.own(style) & FILTER != 0 {
        style.call("filter_command", &[command.to_variant()]);
    } else {
        clear(style, command);
    }
}

fn clear(style: &mut Obj, command: &mut Obj) {
    // Outside the names' borrow: a game's own preset may filter a command itself.
    if STYLE.own(style) & PRESET != 0 {
        style.call("apply_key_preset", &[]);
    } else {
        KEYS.with(|k| set_blocks(k, style));
    }
    KEYS.with(|k| {
        let was: Vector2 = read(command, &k.wish);
        let mut wish = was;
        if wish.y > 0.0 && read::<bool>(style, &k.forward) {
            wish.y = 0.0;
        }
        if wish.y < 0.0 && read::<bool>(style, &k.back) {
            wish.y = 0.0;
        }
        // x is "strafe right", so left is the negative half.
        if wish.x < 0.0 && read::<bool>(style, &k.left) {
            wish.x = 0.0;
        }
        if wish.x > 0.0 && read::<bool>(style, &k.right) {
            wish.x = 0.0;
        }
        // The strafe is the one kept: W+D must not give the diagonal the style exists to remove.
        if wish.x != 0.0 && wish.y != 0.0 && read::<bool>(style, &k.one_strafe) {
            wish.y = 0.0;
        }
        if wish != was {
            write(command, &k.wish, wish);
        }
        let buttons: i64 = read(command, &k.buttons);
        if buttons & CROUCH != 0 && read::<bool>(style, &k.crouch) {
            write(command, &k.buttons, buttons & !CROUCH);
        }
    });
}

fn set_blocks(k: &Keys, style: &mut Obj) {
    // Forward, back, left, right, by `GSFpsStyle.KeyPreset`.
    let blocks = match read::<i64>(style, &k.preset) {
        0 => [false, false, false, false],
        1 => [false, true, true, true],
        2 => [true, true, false, false],
        3 => [false, true, false, false],
        4 => [true, false, true, true],
        _ => return,
    };
    let flags = [&k.forward, &k.back, &k.left, &k.right];
    for (flag, to) in flags.into_iter().zip(blocks) {
        if read::<bool>(style, flag) != to {
            write(style, flag, to);
        }
    }
}
