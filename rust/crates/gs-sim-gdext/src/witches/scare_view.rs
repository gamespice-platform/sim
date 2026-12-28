//! `GSSimWitchScareView`: one frame of mg-look-at-me's `LmScareView`: the demons that stand, the
//! clown that floats and lunges, and the figure or the witch in front of the lens.
//!
//! What a scare starts (its sound, its flash, which figure) is the script's, once per event; it
//! also builds the figures, asked through `_new_demon` and `_new_clown`.

use godot::builtin::AnyArray;
use godot::classes::ColorRect;
use godot::prelude::*;

use super::figure;
use super::scares::{flat, lerp, number, place as spot};
use crate::names::{held, names, read, write};

names!(Keys {
    director, demons, clown, flash, figures = "_figures", scare_figure = "_scare_figure",
    scare_witch = "_scare_witch", scare_left = "_scare_left", scare_total = "_scare_total",
    flash_alpha = "_flash_alpha", jump = "_jump", sway = "_sway", clown_node = "_clown", lunge = "_lunge",
    new_demon = "_new_demon", new_clown = "_new_clown",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How high the clown floats, how far it bobs, and where in front of the lens a lunge ends.
const FLOAT: f64 = 0.75;
const BOB: f64 = 0.08;
const FACE_DROP: Vector3 = Vector3::new(0.0, -0.85, 0.0);
const FACE_AWAY: f32 = 1.15;
/// How fast the flash fades, per second.
const FLASH_FADE: f64 = 2.2;
/// How far below the lens a jump scare's feet are.
const FEET: Vector3 = Vector3::new(0.0, 1.75, 0.0);

/// The heading from one place to another, in radians.
fn toward(v: Vector3) -> f64 {
    f64::from(v.x).atan2(f64::from(v.z))
}

#[allow(clippy::cast_possible_truncation)] // the engine's own rotation
fn turn(node: &mut Gd<Node3D>, y: f64, z: Option<f64>) {
    let mut rotation = node.get_rotation();
    rotation.y = y as f32;
    if let Some(z) = z {
        rotation.z = z as f32;
    }
    node.set_rotation(rotation);
}

/// The demons the director has, each at its place; one it no longer has is freed.
fn demons(view: &mut Gd<Object>, director: &Gd<Object>, k: &Keys) {
    let mut figures: VarDictionary = read(view, &k.figures);
    let mut live: Vec<i64> = Vec::new();
    let standing = director
        .get(&k.demons)
        .try_to::<AnyArray>()
        .map(crate::any_dict::array)
        .unwrap_or_default();
    for demon in standing.iter_shared() {
        let demon = crate::any_dict::element(&demon);
        let id = demon
            .get("id")
            .map_or(0, |v| v.try_to_relaxed::<i64>().unwrap_or(0));
        live.push(id);
        let known = figures.get(id).and_then(|v| v.try_to::<Gd<Node3D>>().ok());
        let figure = known.or_else(|| {
            let made = view
                .call(&k.new_demon, &[id.to_variant()])
                .try_to::<Gd<Node3D>>()
                .ok()?;
            figures.set(id, &made);
            Some(made)
        });
        if let (Some(mut figure), Some(at)) = (figure, spot(&demon, "at")) {
            figure.set_global_position(at);
        }
    }
    for id in figures.keys_array().iter_shared() {
        if live.contains(&id.try_to_relaxed::<i64>().unwrap_or(0)) {
            continue;
        }
        if let Some(Ok(mut gone)) = figures.get(&id).map(|v| v.try_to::<Gd<Node3D>>()) {
            gone.queue_free();
        }
        figures.remove(&id);
    }
}

/// The clown where the director put it, watching; during a lunge it flies at the lens, then is gone.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn clown(view: &mut Gd<Object>, director: &Gd<Object>, delta: f64, eye: Vector3, k: &Keys) {
    let there = crate::any_dict::element(&director.get(&k.clown));
    let mut lunge: VarDictionary = read(view, &k.lunge);
    let node = held::<Node3D>(view, &k.clown_node);
    if there.is_empty() && lunge.is_empty() {
        if let Some(mut node) = node {
            node.set_visible(false);
        }
        return;
    }
    // No model to show: nothing floats and no lunge runs.
    let Some(mut node) = node.or_else(|| view.call(&k.new_clown, &[]).try_to::<Gd<Node3D>>().ok())
    else {
        write(view, &k.lunge, VarDictionary::new());
        return;
    };
    node.set_visible(true);
    if lunge.is_empty() {
        let Some(at) = spot(&there, "at") else { return };
        let sway: f64 = read(view, &k.sway);
        node.set_global_position(
            at + Vector3::new(0.0, (FLOAT + (sway * 0.9).sin() * BOB) as f32, 0.0),
        );
        figure::mouth(&mut node, 0.0);
        figure::watch(&mut node, eye, delta);
        return;
    }
    let left = number(&lunge, "left") - delta;
    lunge.set("left", left);
    let t = 1.0 - (left / number(&lunge, "total").max(0.01)).clamp(0.0, 1.0);
    let from = spot(&lunge, "from").unwrap_or(eye);
    let face = eye + FACE_DROP + (from - eye).normalized_or_zero() * FACE_AWAY;
    node.set_global_position(from.lerp(face, (t * t) as f32));
    figure::mouth(&mut node, 1.0);
    figure::watch(&mut node, eye, delta);
    if left <= 0.0 {
        write(view, &k.lunge, VarDictionary::new());
        node.set_visible(false);
    }
}

/// The lean of the demons, the flash's fade, and the jump scare in front of the lens.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // the engine's own vectors; an id
fn animate(view: &mut Gd<Object>, delta: f64, eye: Vector3, forward: Vector3, k: &Keys) {
    let sway = read::<f64>(view, &k.sway) + delta;
    write(view, &k.sway, sway);
    for (id, node) in read::<VarDictionary>(view, &k.figures).iter_shared() {
        let Ok(mut node) = node.try_to::<Gd<Node3D>>() else {
            continue;
        };
        // Always facing you, with a slow lean: it does not walk, it is simply nearer when you look back.
        let to = eye - node.get_global_position();
        turn(
            &mut node,
            toward(to),
            Some((sway * 1.3 + id.try_to_relaxed::<i64>().unwrap_or(0) as f64).sin() * 0.06),
        );
    }

    let mut alpha: f64 = read(view, &k.flash_alpha);
    if alpha > 0.0 {
        alpha = (alpha - delta * FLASH_FADE).max(0.0);
        write(view, &k.flash_alpha, alpha);
    }
    let mut left: f64 = read(view, &k.scare_left);
    if let Some(mut flash) = held::<ColorRect>(view, &k.flash) {
        let lit = left > 0.0 || alpha > 0.0;
        flash.set_color(if lit {
            Color::from_rgba(1.0, 1.0, 1.0, alpha as f32)
        } else {
            Color::from_rgba(0.0, 0.0, 0.0, 0.0)
        });
    }

    let shown = held::<Node3D>(view, &k.scare_figure);
    let witch = held::<Node3D>(view, &k.scare_witch);
    if left <= 0.0 {
        if let Some(mut shown) = shown {
            shown.queue_free();
            view.set(&k.scare_figure, &Variant::nil());
        }
        if let Some(mut witch) = witch {
            witch.set_visible(false);
        }
        return;
    }
    left -= delta;
    write(view, &k.scare_left, left);
    let jump: VarDictionary = read(view, &k.jump);
    if jump
        .get("style")
        .is_some_and(|v| v.stringify() == GString::from("behind"))
    {
        if let (Some(mut shown), Some(at)) = (shown, spot(&jump, "where")) {
            shown.set_global_position(at);
            turn(&mut shown, toward(eye - at), None);
        }
        return;
    }

    // In front of the lens, a little to one side, lunging in over the first moments.
    let ahead = flat(forward, 0.001);
    let right = ahead.cross(Vector3::UP);
    let progress = 1.0 - (left / read::<f64>(view, &k.scare_total).max(0.01)).clamp(0.0, 1.0);
    let distance = lerp(2.2, 1.0, (progress * 4.0).min(1.0));
    let feet = eye + ahead * distance as f32 + right * number(&jump, "side") as f32 * 0.3 - FEET;
    if let Some(mut shown) = shown {
        shown.set_global_position(feet);
        turn(&mut shown, toward(-ahead), None);
    }
    if let Some(mut witch) = witch.filter(|w| w.is_visible()) {
        figure::place(&mut witch, feet, toward(ahead), 0.0, delta, -1.0);
        figure::see(&mut witch, true, delta);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchScareView {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWitchScareView {
    /// One frame of `view`, after its script has acted on the director's events.
    #[func]
    fn present(&self, mut view: Gd<Object>, delta: f64, eye: Vector3, forward: Vector3) {
        crate::calls::hit("GSSimWitchScareView.present");
        KEYS.with(|k| {
            let Some(director) = held::<Object>(&view, &k.director) else {
                return;
            };
            demons(&mut view, &director, k);
            clown(&mut view, &director, delta, eye, k);
            animate(&mut view, delta, eye, forward, k);
        });
    }
}
