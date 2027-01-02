use super::{Keys, Script, yes};
use crate::names::{held, read, write};
use crate::stock::Stock;
use godot::classes::{AnimationPlayer, Node, Sprite2D};
use godot::prelude::*;
use std::f64::consts::{PI, TAU};

static PLAYER: Stock = Stock::new(
    "gs_player_anim_player_sink.gd",
    &["player", "play", "is_ready_to_play", "advance_to"],
);
static SPRITE: Stock = Stock::new(
    "gs_player_anim_sprite_sink.gd",
    &["target", "play", "is_ready_to_play", "advance_to"],
);
static VISUAL: Stock = Stock::new(
    "gs_player_sprite_visual.gd",
    &[
        "set_row",
        "set_frame",
        "set_facing_angle",
        "_apply_frame",
        "_set_region",
    ],
);
static SHEET: Stock = Stock::new(
    "gs_player_sprite_def.gd",
    &[
        "direction_count",
        "frame_index",
        "frame_rect",
        "draw_offset",
    ],
);
static CLIP: Stock = Stock::new("gs_player_anim_clip.gd", &["name_for_player", "frame_at"]);

pub(super) fn tell(
    driver: &Script,
    k: &Keys,
    method: &StringName,
    clip: Option<&Script>,
    elapsed: f64,
) {
    let Ok(node) = driver.clone().try_cast::<Node>() else {
        return;
    };
    for child in node.get_children().iter_shared() {
        let mut sink = child.upcast::<Object>();
        if !sink.has_method(&k.is_ready_to_play) {
            continue;
        }
        if PLAYER.extends(&sink) && PLAYER.own(&sink) == 0 {
            if *method == k.play
                && let Some(clip) = clip
            {
                play(&mut sink, clip, elapsed);
            }
        } else if SPRITE.extends(&sink) && SPRITE.own(&sink) == 0 {
            if let Some(clip) = clip {
                advance(&mut sink, clip, elapsed);
            }
        } else if yes(&mut sink, &k.is_ready_to_play) {
            sink.call(method, &[clip.cloned().to_variant(), elapsed.to_variant()]);
        }
    }
}

fn target(sink: &mut Script, field: &str, resolve: &str) -> Option<Script> {
    if let Some(target) = held::<Object>(sink, &field.into()) {
        return Some(target);
    }
    sink.call(resolve, &[]).try_to().ok()
}

pub(super) fn play(sink: &mut Script, clip: &Script, elapsed: f64) {
    let Some(mut player) =
        target(sink, "_player", "player").and_then(|p| p.try_cast::<AnimationPlayer>().ok())
    else {
        return;
    };
    let mut wanted: StringName = read(clip, &"clip_name".into());
    if CLIP.own(clip) & 1 != 0 {
        wanted = clip.clone().call("name_for_player", &[]).to();
    } else if wanted == StringName::default() {
        wanted = read(clip, &"id".into());
    }
    if !player.has_animation(&wanted) {
        if read::<bool>(sink, &"warn_on_missing".into()) {
            let mut warned: VarDictionary = read(sink, &"_warned".into());
            if !warned.contains_key(&wanted) {
                warned.set(&wanted, true);
                godot_warn!("player.anim: no such animation '{wanted}'");
            }
        }
        return;
    }
    if read::<StringName>(sink, &"_playing".into()) == wanted && player.is_playing() {
        return;
    }
    write(sink, &"_playing".into(), wanted.clone());
    let blend: f64 = read(clip, &"blend".into());
    let speed: f32 = read(clip, &"speed".into());
    player
        .play_ex()
        .name(&wanted)
        .custom_blend(if blend > 0.0 { blend } else { -1.0 })
        .custom_speed(speed)
        .done();
    if elapsed > 0.0 {
        player.seek_ex(elapsed).update(true).done();
    }
}

pub(super) fn advance(sink: &mut Script, clip: &Script, elapsed: f64) {
    let Some(mut visual) = target(sink, "_target", "target") else {
        return;
    };
    let row: i64 = read(clip, &"row".into());
    let frames = read::<i64>(clip, &"frames".into()).max(1);
    let index = (elapsed * read::<f64>(clip, &"fps".into()) * read::<f64>(clip, &"speed".into()))
        .floor() as i64;
    let frame = if CLIP.own(clip) & 2 != 0 {
        clip.clone().call("frame_at", &[elapsed.to_variant()]).to()
    } else if read::<bool>(clip, &"loops".into()) {
        index.rem_euclid(frames)
    } else {
        index.clamp(0, frames - 1)
    };
    let stock = VISUAL.extends(&visual) && VISUAL.own(&visual) == 0;
    let mut changed = false;
    for (field, method, value) in [("_row", "set_row", row), ("_frame", "set_frame", frame)] {
        if read::<i64>(sink, &field.into()) == value {
            continue;
        }
        write(sink, &field.into(), value);
        if !stock {
            visual.call(method, &[value.to_variant()]);
        } else if read::<i64>(&visual, &field.into()) != value {
            write(&mut visual, &field.into(), value);
            changed = true;
        }
    }
    if changed {
        draw(&mut visual)
    }
}

pub(super) fn facing(driver: &mut Script, angle: f64) {
    write(driver, &"_facing".into(), angle);
    let Ok(node) = driver.clone().try_cast::<Node>() else {
        return;
    };
    for child in node.get_children().iter_shared() {
        let mut sink = child.upcast::<Object>();
        if !sink.has_method("target") {
            continue;
        }
        let visual = if SPRITE.extends(&sink) && SPRITE.own(&sink) & 1 == 0 {
            target(&mut sink, "_target", "target")
        } else {
            sink.call("target", &[]).try_to().ok()
        };
        let Some(mut visual) = visual else { continue };
        if VISUAL.extends(&visual) && VISUAL.own(&visual) == 0 {
            turn(&mut visual, angle);
        } else if visual.has_method("set_facing_angle") {
            visual.call("set_facing_angle", &[angle.to_variant()]);
        }
    }
}

fn directions(sheet: &Script) -> i64 {
    match read::<i64>(sheet, &"directions".into()) {
        1 => 2,
        2 => 4,
        3 => 8,
        _ => 1,
    }
}

fn resolve(angle: f64, count: i64, mirror: bool, first: i64) -> (i64, bool) {
    if count <= 1 {
        return (0, false);
    }
    if count == 2 {
        let left = godot::global::wrapf(angle, -PI, PI).abs() > PI * 0.5;
        return (first + i64::from(left && !mirror), left && mirror);
    }
    let sector = TAU / count as f64;
    let raw =
        ((godot::global::wrapf(angle, 0.0, TAU) + sector * 0.5) / sector).floor() as i64 % count;
    if mirror && raw > count / 2 {
        (first + count - raw, true)
    } else {
        (first + raw, false)
    }
}

pub(super) fn turn(visual: &mut Script, angle: f64) {
    let Some(mut sheet) = held::<Object>(visual, &"_def".into()) else {
        return;
    };
    let count = if SHEET.own(&sheet) & 1 != 0 {
        sheet.call("direction_count", &[]).to()
    } else {
        directions(&sheet)
    };
    let (index, flip) = resolve(
        angle,
        count,
        read(&sheet, &"mirror_left".into()),
        read(&sheet, &"first_direction".into()),
    );
    if let Some(old) = held::<Object>(visual, &"_facing".into())
        && read::<i64>(&old, &"index".into()) == index
        && read::<bool>(&old, &"flip_h".into()) == flip
    {
        return;
    }
    let Some(mut facing) = held::<Object>(visual, &"_facing_cache".into()) else {
        return;
    };
    write(&mut facing, &"index".into(), index);
    write(&mut facing, &"flip_h".into(), flip);
    write(visual, &"_facing".into(), facing);
    draw(visual);
}

pub(super) fn draw(visual: &mut Script) {
    let Some(mut sheet) = held::<Object>(visual, &"_def".into()) else {
        return;
    };
    let Some(base) = held::<Sprite2D>(visual, &"_base".into()) else {
        return;
    };
    let (direction, flip) = held::<Object>(visual, &"_facing".into()).map_or((0, false), |f| {
        (
            read::<i64>(&f, &"index".into()),
            read::<bool>(&f, &"flip_h".into()),
        )
    });
    let row: i64 = read(visual, &"_row".into());
    let frame: i64 = read(visual, &"_frame".into());
    let size: Vector2i = read(&sheet, &"frame_size".into());
    let scale = read::<i64>(&sheet, &"pixel_scale".into());
    let (rect, mut offset) = if SHEET.own(&sheet) != 0 {
        let index = sheet.call(
            "frame_index",
            &[row.to_variant(), direction.to_variant(), frame.to_variant()],
        );
        let rect: Rect2i = sheet.call("frame_rect", &[index]).to();
        let offset: Vector2 = sheet.call("draw_offset", &[]).to();
        (rect, offset / scale.max(1) as f32)
    } else {
        let rows = read::<i64>(&sheet, &"rows".into()).max(1);
        let columns = read::<i64>(&sheet, &"columns".into()).max(1);
        let y = (row * directions(&sheet) + direction).clamp(0, rows - 1);
        let x = frame.clamp(0, columns - 1);
        let anchor: Vector2 = read(&sheet, &"anchor".into());
        (
            Rect2i::new(Vector2i::new(x as i32 * size.x, y as i32 * size.y), size),
            -size.to_vector2() * anchor * scale as f32 / scale.max(1) as f32,
        )
    };
    let layers: VarDictionary = read(visual, &"_layers".into());
    let sprites = std::iter::once(base).chain(
        layers
            .iter_shared()
            .filter_map(|(_, v)| v.try_to::<Gd<Sprite2D>>().ok()),
    );
    if VISUAL.own(visual) & 16 != 0 {
        for sprite in sprites {
            visual.call(
                "_set_region",
                &[
                    sprite.to_variant(),
                    rect.to_variant(),
                    flip.to_variant(),
                    offset.to_variant(),
                ],
            );
        }
        return;
    }
    if flip {
        offset.x += rect.size.x as f32;
    }
    let region = Rect2::new(rect.position.to_vector2(), rect.size.to_vector2());
    for mut sprite in sprites {
        sprite.set_region_rect(region);
        sprite.set_flip_h(flip);
        sprite.set_position(offset);
    }
}
