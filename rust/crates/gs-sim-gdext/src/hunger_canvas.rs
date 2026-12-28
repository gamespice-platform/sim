//! `GSSimHungerCanvas`: what Hungario's renderer draws, one call a layer, onto the item whose `_draw` is running.
//!
//! The script picks the colours and the order of the layers. Avatars stay its nodes: `monsters` answers where each
//! rider sits.

use crate::hunger::read;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CanvasItem, Font};
use godot::prelude::*;
use std::f32::consts::TAU;

/// The clouds: a cell's side, and how much of the camera's movement they do not follow.
const CLOUD_CELL: f32 = 900.0;
const CLOUD_PARALLAX: f32 = 0.3;
const CLOUD_WHITEN: f64 = 0.6;
const CLOUD_REACH: f32 = 450.0;
/// The floor's grid.
const GRID_STEP: f32 = 260.0;
/// A monster's effect bits that show.
const RUSH: i64 = 1 << 1;
const RIND: i64 = 1 << 3;
const FROSTED: i64 = 1 << 4;
const MERGE_READY: i64 = 1 << 5;
const PROTECTED: i64 = 1 << 6;
const RUSH_COLOUR: Color = Color::from_rgb(1.00, 0.72, 0.20);
const RIND_COLOUR: Color = Color::from_rgb(0.35, 0.85, 0.60);
const FROST: Color = Color::from_rgb(0.55, 0.80, 1.00);
/// A step longer than this was a respawn, not a movement, unless the piece is itself bigger.
const JUMP: f64 = 64.0;

type Obj = Gd<Object>;

struct Names {
    id: StringName,
    alive: StringName,
    pieces: StringName,
    colour: StringName,
    display_name: StringName,
    state: StringName,
    position: StringName,
    radius: StringName,
    mass: StringName,
    flags: StringName,
    drawn_from: StringName,
    drawn_two_back: StringName,
}

impl Names {
    fn new() -> Self {
        Self {
            id: "id".into(),
            alive: "alive".into(),
            pieces: "pieces".into(),
            colour: "colour".into(),
            display_name: "display_name".into(),
            state: "state".into(),
            position: "position".into(),
            radius: "radius".into(),
            mass: "mass".into(),
            flags: "flags".into(),
            drawn_from: "drawn_from".into(),
            drawn_two_back: "drawn_two_back".into(),
        }
    }
}

fn faded(colour: Color, alpha: f32) -> Color {
    Color::from_rgba(colour.r, colour.g, colour.b, alpha)
}

fn ring(canvas: &mut Gd<CanvasItem>, at: Vector2, radius: f32, points: i32, colour: Color, width: f32) {
    canvas
        .draw_arc_ex(at, radius, 0.0, TAU, points, colour)
        .width(width)
        .done();
}

fn line(canvas: &mut Gd<CanvasItem>, from: Vector2, to: Vector2, colour: Color, width: f32) {
    canvas.draw_line_ex(from, to, colour).width(width).done();
}

/// Whether a disc reaches into `view`, by the square around it.
fn seen(view: Rect2, at: Vector2, radius: f32) -> bool {
    let end = view.position + view.size;
    at.x >= view.position.x - radius
        && at.y >= view.position.y - radius
        && at.x < end.x + radius
        && at.y < end.y + radius
}

/// One number a cloud cell, the same on every machine.
fn cloud_hash(x: i64, y: i64) -> i64 {
    let mut h = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ 0x5bd1_e995;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)).wrapping_abs()
}

fn cloud_unit(h: i64, slot: i64) -> f32 {
    ((h >> (slot * 5)) & 1023) as f32 / 1023.0
}

/// The drawn piece: where, how big, its mass and its flags.
struct Drawn {
    id: i64,
    at: Vector2,
    radius: f64,
    mass: f64,
    flags: i64,
}

/// Where a piece is drawn `alpha` of the way through its last step; as the script's `drawn_position`.
fn between(from: Vector2, two_back: Vector2, to: Vector2, radius: f64, alpha: f64) -> Vector2 {
    if !from.is_finite() {
        return to;
    }
    let step = to - from;
    if f64::from(step.length()) > (radius * 2.0).max(JUMP) {
        return to;
    }
    if alpha > 1.0 {
        to + step * (alpha - 1.0).min(1.0) as f32
    } else if alpha < 0.0 {
        if two_back.is_finite() {
            two_back.lerp(from, (alpha + 1.0).max(0.0) as f32)
        } else {
            from
        }
    } else {
        from.lerp(to, alpha as f32)
    }
}

fn drawn(names: &Names, piece: &Obj, alpha: Option<f64>) -> Option<Drawn> {
    let state = read::<Obj>(piece, &names.state)?;
    let to = read::<Vector2>(&state, &names.position)?;
    let radius = read::<f64>(&state, &names.radius)?;
    let at = match alpha {
        Some(alpha) => between(
            read(piece, &names.drawn_from)?,
            read(piece, &names.drawn_two_back)?,
            to,
            radius,
            alpha,
        ),
        None => to,
    };
    Some(Drawn {
        id: read(piece, &names.id)?,
        at,
        radius,
        mass: read(&state, &names.mass)?,
        flags: read(&state, &names.flags).unwrap_or_default(),
    })
}

/// Everything a monster has on the field.
fn pieces(names: &Names, monster: &Obj, alpha: Option<f64>) -> Vec<Drawn> {
    read::<AnyArray>(monster, &names.pieces)
        .map(|own| {
            own.iter_shared()
                .filter_map(|piece| piece.try_to::<Obj>().ok())
                .filter_map(|piece| drawn(names, &piece, alpha))
                .collect()
        })
        .unwrap_or_default()
}

fn approx(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (0.00001 * a.abs()).max(0.00001)
}

/// The piece the rider sits on: the biggest, the lowest id between equals.
fn rider(pieces: &[Drawn]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, piece) in pieces.iter().enumerate() {
        let better = match best {
            None => true,
            Some(b) if approx(piece.mass, pieces[b].mass) => piece.id < pieces[b].id,
            Some(b) => piece.mass > pieces[b].mass,
        };
        if better {
            best = Some(i);
        }
    }
    best
}

/// The colour of the ring that says who could eat whom, if either could.
fn verdict(mine: f64, theirs: f64, ratio: f64, colours: &[Color]) -> Option<Color> {
    if mine >= theirs * ratio {
        colours.first().copied()
    } else if theirs >= mine * ratio {
        colours.get(1).copied()
    } else {
        None
    }
}

fn body(canvas: &mut Gd<CanvasItem>, piece: &Drawn, base: Color, mine: bool, ridden: bool) {
    let mut colour = base;
    if piece.flags & FROSTED != 0 {
        colour = colour.lerp(FROST, 0.45);
    }
    if piece.flags & PROTECTED != 0 {
        colour.a = 0.65;
    }
    let (at, radius) = (piece.at, piece.radius as f32);
    canvas.draw_circle(at, radius * 1.15, faded(colour, 0.13));
    canvas.draw_circle(at, radius, colour);
    if mine {
        ring(canvas, at, radius, 48, Color::WHITE, 3.0);
    } else {
        ring(canvas, at, radius, 48, colour.darkened(0.45), 2.0);
    }
    if piece.flags & RUSH != 0 {
        ring(canvas, at, radius + 6.0, 48, RUSH_COLOUR, 2.0);
    }
    if piece.flags & RIND != 0 {
        ring(canvas, at, radius + 11.0, 48, RIND_COLOUR, 2.0);
    }
    if piece.flags & MERGE_READY != 0 && !ridden {
        let pale = Color::from_rgba(1.0, 1.0, 1.0, 0.35);
        ring(canvas, at, radius * 0.72, 32, pale, 1.5);
    }
}

fn title(canvas: &mut Gd<CanvasItem>, font: &Gd<Font>, text: &GString, piece: &Drawn, mine: bool) {
    let size = ((piece.radius * 0.34) as i32).clamp(11, 34);
    let width = font.get_string_size_ex(text).font_size(size).done().x;
    let at = piece.at + Vector2::new(-width * 0.5, (piece.radius + f64::from(size) + 4.0) as f32);
    let ink = if mine {
        Color::from_rgb(0.06, 0.08, 0.18)
    } else {
        Color::from_rgb(0.16, 0.20, 0.34)
    };
    for (at, colour) in [
        (at + Vector2::ONE, Color::from_rgba(1.0, 1.0, 1.0, 0.7)),
        (at, ink),
    ] {
        canvas
            .draw_string_ex(font, at, text)
            .font_size(size)
            .modulate(colour)
            .done();
    }
}

/// The renderer's layers. Holds only the property names.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungerCanvas {
    #[init(val = Names::new())]
    names: Names,
}

#[godot_api]
impl GSSimHungerCanvas {
    /// The void, the floor, its clouds and grid, and the wall. `colours`: void, floor, grid line, wall.
    #[func]
    fn ground(
        &self,
        mut canvas: Gd<CanvasItem>,
        view: Rect2,
        arena: Rect2,
        anchor: Vector2,
        colours: PackedColorArray,
    ) {
        crate::calls::hit("GSSimHungerCanvas.ground");
        let &[void, floor, grid, wall] = colours.as_slice() else {
            return;
        };
        let canvas = &mut canvas;
        canvas.draw_rect(view, void);
        canvas.draw_rect(arena, floor);
        clouds(canvas, view, arena, anchor, floor.lerp(Color::WHITE, CLOUD_WHITEN));

        let (end, far) = (view.position + view.size, arena.position + arena.size);
        let near = Vector2::new(
            view.position.x.max(arena.position.x),
            view.position.y.max(arena.position.y),
        );
        let last = Vector2::new(end.x.min(far.x), end.y.min(far.y));
        let mut x = (view.position.x / GRID_STEP).floor() * GRID_STEP;
        while x <= end.x {
            if x >= arena.position.x && x <= far.x {
                line(canvas, Vector2::new(x, near.y), Vector2::new(x, last.y), grid, 1.0);
            }
            x += GRID_STEP;
        }
        let mut y = (view.position.y / GRID_STEP).floor() * GRID_STEP;
        while y <= end.y {
            if y >= arena.position.y && y <= far.y {
                line(canvas, Vector2::new(near.x, y), Vector2::new(last.x, y), grid, 1.0);
            }
            y += GRID_STEP;
        }
        for (alpha, width) in [(0.09, 16.0), (0.20, 7.0), (0.85, 2.0)] {
            canvas
                .draw_rect_ex(arena, faded(wall, alpha))
                .filled(false)
                .width(width)
                .done();
        }
    }

    /// The rocks in view, `blocks` as x, y and radius.
    #[func]
    fn layout(
        &self,
        mut canvas: Gd<CanvasItem>,
        view: Rect2,
        blocks: PackedVector3Array,
        rock: Color,
        rim: Color,
    ) {
        crate::calls::hit("GSSimHungerCanvas.layout");
        for block in blocks.as_slice() {
            let (at, radius) = (Vector2::new(block.x, block.y), block.z);
            if !seen(view, at, radius) {
                continue;
            }
            canvas.draw_circle(at, radius, rock);
            ring(&mut canvas, at, radius, 48, rim, 3.0);
            ring(&mut canvas, at, radius * 0.82, 40, faded(rim, 0.22), 2.0);
        }
    }

    /// The placed hazards in view: x, y and radius each, with an effect (0 block, 1 burst, 2 lure) and a colour.
    #[func]
    fn hazards(
        &self,
        mut canvas: Gd<CanvasItem>,
        view: Rect2,
        places: PackedVector3Array,
        effects: PackedInt64Array,
        colours: PackedColorArray,
    ) {
        crate::calls::hit("GSSimHungerCanvas.hazards");
        let canvas = &mut canvas;
        let rows = places.as_slice().iter().zip(effects.as_slice()).zip(colours.as_slice());
        for ((place, &effect), &colour) in rows {
            let (at, radius) = (Vector2::new(place.x, place.y), place.z);
            if !seen(view, at, radius) {
                continue;
            }
            match effect {
                1 => {
                    canvas.draw_circle(at, radius * 0.55, faded(colour, 0.35));
                    for step in 0..8 {
                        let out = Vector2::from_angle(TAU * step as f32 / 8.0) * radius;
                        line(canvas, at + out * 0.45, at + out, colour, 3.0);
                    }
                }
                2 => {
                    canvas.draw_circle(at, radius, faded(colour, 0.18));
                    ring(canvas, at, radius, 28, faded(colour, 0.6), 2.0);
                }
                _ => {
                    canvas.draw_circle(at, radius, colour);
                    ring(canvas, at, radius, 32, colour.darkened(0.4), 2.5);
                }
            }
        }
    }

    /// The hunters alive and in view, ringed in `colours` (prey, threat) by `my_mass`, 0 for no rings. `masses` is a
    /// kind's mass by its id.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hunters(
        &self,
        mut canvas: Gd<CanvasItem>,
        view: Rect2,
        hunters: AnyDictionary,
        masses: AnyDictionary,
        my_mass: f64,
        ratio: f64,
        colours: PackedColorArray,
    ) {
        crate::calls::hit("GSSimHungerCanvas.hunters");
        let canvas = &mut canvas;
        for row in hunters.values_shared() {
            let Ok(row) = row.try_to::<VarDictionary>() else {
                continue;
            };
            let flag = row.get("alive").and_then(|v| v.try_to::<bool>().ok());
            let at = row.get("at").and_then(|v| v.try_to::<Vector2>().ok());
            let radius = row.get("radius").and_then(|v| v.try_to::<f64>().ok());
            let (Some(true), Some(at), Some(radius)) = (flag, at, radius) else {
                continue;
            };
            let radius = radius as f32;
            if !seen(view, at, radius) {
                continue;
            }
            canvas.draw_circle(at, radius, Color::from_rgba(0.28, 0.22, 0.32, 0.92));
            ring(canvas, at, radius, 40, Color::from_rgb(0.55, 0.42, 0.62), 2.0);
            for step in 0..6 {
                let out = Vector2::from_angle(TAU * step as f32 / 6.0 + at.x * 0.01) * radius;
                line(canvas, at + out * 0.8, at + out * 1.25, Color::from_rgb(0.62, 0.48, 0.70), 2.0);
            }
            if my_mass <= 0.0 {
                continue;
            }
            let mass = row
                .get("kind")
                .and_then(|kind| masses.get(&kind))
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or_default();
            if let Some(colour) = verdict(my_mass, mass, ratio, colours.as_slice()) {
                ring(canvas, at, radius + 6.0, 40, colour, 2.5);
            }
        }
    }

    /// Every monster in view with its rings and its name. `alpha` is how far through the tick the frame is and
    /// `everyone` whether it moves all of them, not only `me`; `colours` (prey, threat) is empty for no threat rings
    /// and `font` null for no names. Answers four numbers a rider: its monster's place in `monsters`, x, y and the
    /// radius of the piece it sits on.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn monsters(
        &self,
        mut canvas: Gd<CanvasItem>,
        view: Rect2,
        monsters: AnyArray,
        me: i64,
        alpha: f64,
        everyone: bool,
        ratio: f64,
        colours: PackedColorArray,
        font: Option<Gd<Font>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimHungerCanvas.monsters");
        let names = &self.names;
        let canvas = &mut canvas;
        let mut crowd = Vec::new();
        let mut biggest = 0.0_f64;
        for (i, monster) in monsters.iter_shared().enumerate() {
            let Ok(monster) = monster.try_to::<Obj>() else {
                continue;
            };
            if read::<bool>(&monster, &names.alive) != Some(true) {
                continue;
            }
            let mine = read::<i64>(&monster, &names.id) == Some(me);
            let own = pieces(names, &monster, (mine || everyone).then_some(alpha));
            if mine {
                biggest = own.iter().fold(0.0, |most, piece| piece.mass.max(most));
            }
            crowd.push((i, monster, mine, own));
        }
        let mut out: Vec<f64> = Vec::new();
        for (i, monster, mine, own) in crowd {
            let ridden = rider(&own);
            let colour: Color = read(&monster, &names.colour).unwrap_or(Color::WHITE);
            for (n, piece) in own.iter().enumerate() {
                if !seen(view, piece.at, piece.radius as f32) {
                    continue;
                }
                body(canvas, piece, colour, mine, ridden == Some(n));
                if mine || biggest <= 0.0 {
                    continue;
                }
                if let Some(colour) = verdict(biggest, piece.mass, ratio, colours.as_slice()) {
                    ring(canvas, piece.at, piece.radius as f32 + 4.0, 40, colour, 2.0);
                }
            }
            let Some(piece) = ridden.map(|n| &own[n]) else {
                continue;
            };
            out.extend([i as f64, f64::from(piece.at.x), f64::from(piece.at.y), piece.radius]);
            if let Some(font) = &font {
                let text: GString = read(&monster, &names.display_name).unwrap_or_default();
                title(canvas, font, &text, piece, mine);
            }
        }
        PackedFloat64Array::from(&out[..])
    }
}

/// The clouds on the floor, hashed a cell each, drifting against the camera; only whole ones inside the arena.
fn clouds(canvas: &mut Gd<CanvasItem>, view: Rect2, arena: Rect2, anchor: Vector2, colour: Color) {
    let offset = anchor * (1.0 - CLOUD_PARALLAX);
    let from = view.position - offset - Vector2::ONE * CLOUD_REACH;
    let to = view.position + view.size - offset + Vector2::ONE * CLOUD_REACH;
    for cy in (from.y / CLOUD_CELL).floor() as i64..=(to.y / CLOUD_CELL).ceil() as i64 {
        for cx in (from.x / CLOUD_CELL).floor() as i64..=(to.x / CLOUD_CELL).ceil() as i64 {
            let h = cloud_hash(cx, cy);
            if h % 2 != 0 {
                continue;
            }
            let at = Vector2::new(
                (cx as f32 + cloud_unit(h, 1)) * CLOUD_CELL,
                (cy as f32 + cloud_unit(h, 2)) * CLOUD_CELL,
            ) + offset;
            let size = CLOUD_CELL * (0.12 + cloud_unit(h, 3) * 0.10);
            if !seen(arena, at, -size * 2.2) {
                continue;
            }
            for i in 0..4 {
                let along = i as f32 - 1.5;
                let puff = at + Vector2::new(along * size * 0.7, (along.abs() - 0.75) * size * 0.25);
                let radius = if i == 0 || i == 3 { size * 0.75 } else { size };
                canvas.draw_circle(puff, radius, colour);
            }
        }
    }
}
